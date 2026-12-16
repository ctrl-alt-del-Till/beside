//! Missing covers from the Cover Art Archive: MusicBrainz finds releases by album and album
//! artist, the user picks one in a dialog, and only then the front cover goes into the tags of
//! the chosen tracks (one song or one album, never the whole library).

use super::edit::EditResult;
use super::scanner::Scope;
use super::tag_writer::{CoverChange, TagChanges, write_tags};
use super::Library;
use crate::errors::{err, err0};
use crate::USER_AGENT;
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

const MB: &str = "https://musicbrainz.org/ws/2/release";
const CAA: &str = "https://coverartarchive.org/release";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CoverCandidate {
    /// MusicBrainz release id.
    pub mbid: String,
    pub title: String,
    pub artist: String,
    pub date: Option<String>,
    pub country: Option<String>,
    /// "CD", "Digital Media", "2×Vinyl" …
    pub media: Option<String>,
    pub track_count: Option<i64>,
    /// Small preview (loaded by the dialog; missing art just fails to load there).
    pub thumb: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverSearch {
    pub artist: String,
    pub album: String,
    pub candidates: Vec<CoverCandidate>,
}

/// Quotes a value for the MusicBrainz (Lucene) query.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

pub fn search_url(artist: &str, album: &str) -> String {
    let mut q = format!("release:{}", quoted(album));
    if !artist.trim().is_empty() && !super::compilations::is_various(artist) {
        q.push_str(&format!(" AND artist:{}", quoted(artist)));
    }
    format!("{MB}?query={}&fmt=json&limit=15", enc(&q))
}

/// Releases from a MusicBrainz search, only those the archive has a front cover for (when the
/// search says so), best score first, without exact repeats.
pub fn parse_releases(v: &Value) -> Vec<CoverCandidate> {
    let Some(list) = v.get("releases").and_then(Value::as_array) else { return Vec::new() };
    let mut out: Vec<CoverCandidate> = Vec::new();
    for r in list {
        let Some(mbid) = r.get("id").and_then(Value::as_str) else { continue };
        // The search tells whether there is art; "false" means none, missing means unknown.
        if r.pointer("/cover-art-archive/front").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let artist = r
            .get("artist-credit")
            .and_then(Value::as_array)
            .map(|credits| {
                credits
                    .iter()
                    .map(|c| {
                        let name = c.get("name").and_then(Value::as_str).unwrap_or_default();
                        format!("{name}{}", c.get("joinphrase").and_then(Value::as_str).unwrap_or_default())
                    })
                    .collect::<String>()
            })
            .unwrap_or_default();
        let media = r.get("media").and_then(Value::as_array).map(|m| {
            let formats: Vec<String> = m.iter().filter_map(|x| x.get("format").and_then(Value::as_str).map(str::to_string)).collect();
            match formats.first() {
                Some(f) if formats.len() > 1 && formats.iter().all(|x| x == f) => format!("{}×{f}", formats.len()),
                _ => formats.join(" + "),
            }
        });
        let c = CoverCandidate {
            mbid: mbid.to_string(),
            title: r.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),
            artist,
            date: r.get("date").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
            country: r.get("country").and_then(Value::as_str).map(str::to_string),
            media: media.filter(|m| !m.is_empty()),
            track_count: r.get("track-count").and_then(Value::as_i64),
            thumb: format!("{CAA}/{mbid}/front-250"),
        };
        if !out.iter().any(|o| o.mbid == c.mbid) {
            out.push(c);
        }
    }
    out
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .build()
        .into()
}

/// Album artist and album of the tracks (the most common pair), and their paths.
struct Context {
    artist: String,
    album: String,
    paths: Vec<String>,
}

fn context(lib: &Library, track_ids: &[i64]) -> Result<Context, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare_cached("SELECT path, COALESCE(NULLIF(album_artist, ''), artist), album FROM tracks WHERE id = ?1")
        .map_err(|e| e.to_string())?;
    let mut pairs: std::collections::HashMap<(String, String), usize> = Default::default();
    let mut paths = Vec::new();
    for &id in track_ids {
        if let Ok((path, artist, album)) =
            stmt.query_row([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default())))
        {
            *pairs.entry((artist, album)).or_default() += 1;
            paths.push(path);
        }
    }
    let ((artist, album), _) = pairs.into_iter().max_by_key(|(_, n)| *n).ok_or_else(|| err0("cover.no_tracks"))?;
    Ok(Context { artist, album, paths })
}

/// Searches MusicBrainz for releases matching the tracks' album. Writes nothing.
#[tauri::command]
pub async fn cover_search(track_ids: Vec<i64>, query: Option<String>, lib: State<'_, Library>) -> Result<CoverSearch, String> {
    let Context { artist, album, .. } = context(&lib, &track_ids)?;
    // A typed query replaces the album title (e.g. for a differently spelled release).
    let album = query.map(|q| q.trim().to_string()).filter(|q| !q.is_empty()).unwrap_or(album);
    if album.trim().is_empty() {
        return Err(err0("cover.no_album"));
    }
    let url = search_url(&artist, &album);
    tauri::async_runtime::spawn_blocking(move || {
        let mut r = agent().get(&url).header("Accept", "application/json").call().map_err(|e| err("cover.unreachable", e))?;
        match r.status().as_u16() {
            200 => {}
            503 | 429 => return Err(err0("cover.rate_limited")),
            s => return Err(err("cover.http_status", s)),
        }
        let body = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        Ok(CoverSearch { artist, album, candidates: parse_releases(&v) })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Image bytes look like a JPEG or PNG (the archive answers errors as HTML).
pub fn is_image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF]) || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

/// Downloads the release's front cover (1200 px) and writes it into the tracks' tags.
#[tauri::command]
pub async fn cover_apply(mbid: String, track_ids: Vec<i64>, app: AppHandle, lib: State<'_, Library>) -> Result<EditResult, String> {
    if !mbid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') || mbid.is_empty() {
        return Err(err0("cover.bad_release"));
    }
    let paths = context(&lib, &track_ids)?.paths;
    let (result, mut dirs) = tauri::async_runtime::spawn_blocking(move || -> Result<(EditResult, Vec<PathBuf>), String> {
        let mut r = agent().get(&format!("{CAA}/{mbid}/front-1200")).call().map_err(|e| err("cover.unreachable", e))?;
        match r.status().as_u16() {
            200 => {}
            404 => return Err(err0("cover.no_art")),
            s => return Err(err("cover.http_status", s)),
        }
        let bytes = r.body_mut().with_config().limit(30 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?;
        if !is_image(&bytes) {
            return Err(err0("cover.no_art"));
        }
        let cover = CoverChange::Set(bytes);
        let mut result = EditResult { written: 0, failed: Vec::new() };
        let mut dirs = Vec::new();
        for path in &paths {
            let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if crate::navidrome::is_remote(path) {
                result.failed.push(format!("{name}: {}", err0("navidrome.read_only")));
                continue;
            }
            let p = PathBuf::from(path);
            match write_tags(&p, &TagChanges::default(), &cover) {
                Ok(()) => {
                    result.written += 1;
                    if let Some(d) = p.parent() {
                        dirs.push(d.to_path_buf());
                    }
                }
                Err(e) => result.failed.push(format!("{name}: {e}")),
            }
        }
        Ok((result, dirs))
    })
    .await
    .map_err(|e| e.to_string())??;
    if !dirs.is_empty() {
        dirs.sort();
        dirs.dedup();
        app.state::<Library>().request_scan(app.clone(), Scope::Subtrees(dirs));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn search_url_quotes_and_skips_various_artists() {
        let u = search_url("Depeche Mode", "Violator");
        assert!(u.contains("release%3A%22Violator%22%20AND%20artist%3A%22Depeche%20Mode%22"), "{u}");
        let u = search_url("Various Artists", "Say \"Hi\"");
        assert!(u.contains("release%3A%22Say%20%5C%22Hi%5C%22%22&"), "{u}");
        assert!(!u.contains("artist"));
    }

    #[test]
    fn parses_releases_and_drops_those_without_art() {
        let v = json!({"releases": [
            {"id": "a1", "title": "Violator", "date": "1990-03-19", "country": "GB", "track-count": 9,
             "artist-credit": [{"name": "Depeche Mode", "joinphrase": ""}],
             "media": [{"format": "CD"}], "cover-art-archive": {"front": true}},
            {"id": "b2", "title": "Violator", "cover-art-archive": {"front": false}},
            {"id": "c3", "title": "Violator", "artist-credit": [{"name": "A", "joinphrase": " & "}, {"name": "B"}],
             "media": [{"format": "Vinyl"}, {"format": "Vinyl"}]},
            {"id": "a1", "title": "dup"}
        ]});
        let c = parse_releases(&v);
        assert_eq!(c.iter().map(|c| c.mbid.as_str()).collect::<Vec<_>>(), vec!["a1", "c3"]);
        assert_eq!(c[0].media.as_deref(), Some("CD"));
        assert_eq!(c[0].thumb, "https://coverartarchive.org/release/a1/front-250");
        assert_eq!(c[1].artist, "A & B");
        assert_eq!(c[1].media.as_deref(), Some("2×Vinyl"));
        assert_eq!(c[1].date, None);
    }

    #[test]
    fn image_check() {
        assert!(is_image(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(is_image(b"\x89PNG\r\n\x1a\nxxxx"));
        assert!(!is_image(b"<html>"));
    }
}
