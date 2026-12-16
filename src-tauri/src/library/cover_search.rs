//! Missing covers from the Cover Art Archive (MusicBrainz finds releases by album and album
//! artist) and, when a Discogs token is set, from Discogs. The user picks one in a dialog, and
//! only then the front cover goes into the tags of the chosen tracks (one song or one album,
//! never the whole library).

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
    /// Where the release comes from.
    pub source: Source,
    /// MusicBrainz release id or Discogs release id.
    pub id: String,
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

#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Musicbrainz,
    Discogs,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverSearch {
    pub artist: String,
    pub album: String,
    pub candidates: Vec<CoverCandidate>,
    /// Whether Discogs was asked too (a token is set).
    pub discogs: bool,
    /// Errors of a source that failed while the other one answered (`err:` codes).
    pub warnings: Vec<String>,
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
            source: Source::Musicbrainz,
            id: mbid.to_string(),
            title: r.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),
            artist,
            date: r.get("date").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
            country: r.get("country").and_then(Value::as_str).map(str::to_string),
            media: media.filter(|m| !m.is_empty()),
            track_count: r.get("track-count").and_then(Value::as_i64),
            thumb: format!("{CAA}/{mbid}/front-250"),
        };
        if !out.iter().any(|o| o.id == c.id) {
            out.push(c);
        }
    }
    out
}

/// Discogs search hits as candidates. Search titles read "Artist - Title"; hits without an
/// image (Discogs then sends a spacer) are dropped, there is nothing to take from them.
pub fn discogs_candidates(hits: Vec<super::discogs::ReleaseHit>) -> Vec<CoverCandidate> {
    hits.into_iter()
        .filter_map(|h| {
            let thumb = h.thumb.filter(|t| t.starts_with("https://") && !t.contains("spacer.gif"))?;
            let (artist, title) = match h.title.split_once(" - ") {
                Some((a, t)) => (super::discogs::clean_name(a), t.trim().to_string()),
                None => (String::new(), h.title.clone()),
            };
            Some(CoverCandidate {
                source: Source::Discogs,
                id: h.id.to_string(),
                title,
                artist,
                date: h.year,
                country: h.country,
                media: h.format,
                track_count: None,
                thumb,
            })
        })
        .collect()
}

/// Discogs searches all fields at once: album alone for compilations, else artist and album.
pub fn discogs_query(artist: &str, album: &str) -> String {
    if artist.trim().is_empty() || super::compilations::is_various(artist) {
        album.trim().to_string()
    } else {
        format!("{} {}", artist.trim(), album.trim())
    }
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

fn search_musicbrainz(url: &str) -> Result<Vec<CoverCandidate>, String> {
    use super::artist_info::{MB_PAUSE, mb_wait};
    // Shares MusicBrainz' rate limit with the artist info; when busy, wait and try again.
    let mut attempt = 0;
    let mut r = loop {
        mb_wait(MB_PAUSE);
        let r = agent().get(url).header("Accept", "application/json").call().map_err(|e| err("cover.unreachable", e))?;
        match r.status().as_u16() {
            200 => break r,
            503 | 429 if attempt < 3 => {
                attempt += 1;
                std::thread::sleep(MB_PAUSE * (2 * attempt));
            }
            503 | 429 => return Err(err0("cover.rate_limited")),
            s => return Err(err("cover.http_status", s)),
        }
    };
    let body = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok(parse_releases(&v))
}

fn search_discogs(query: &str, token: &str) -> Result<Vec<CoverCandidate>, String> {
    use super::discogs::{Http, UreqHttp, check, parse_search};
    let (status, body) = UreqHttp::new().get(
        "/database/search",
        &[("type", "release".into()), ("q", query.to_string()), ("per_page", "15".into())],
        token,
    )?;
    Ok(discogs_candidates(parse_search(&check(status, body)?)))
}

/// Searches MusicBrainz and (with a token) Discogs at the same time. Writes nothing. One source
/// failing only gives a warning as long as the other one answers.
#[tauri::command]
pub async fn cover_search(track_ids: Vec<i64>, query: Option<String>, lib: State<'_, Library>) -> Result<CoverSearch, String> {
    let Context { artist, album, .. } = context(&lib, &track_ids)?;
    // A typed query replaces the album title (e.g. for a differently spelled release).
    let album = query.map(|q| q.trim().to_string()).filter(|q| !q.is_empty()).unwrap_or(album);
    if album.trim().is_empty() {
        return Err(err0("cover.no_album"));
    }
    let token = super::discogs::token(&lib).ok();
    let url = search_url(&artist, &album);
    let dq = discogs_query(&artist, &album);
    tauri::async_runtime::spawn_blocking(move || {
        let (mb, dc) = std::thread::scope(|s| {
            let dc = token.as_deref().map(|t| s.spawn(|| search_discogs(&dq, t)));
            let mb = search_musicbrainz(&url);
            (mb, dc.map(|h| h.join().unwrap_or_else(|_| Err("discogs search panicked".into()))))
        });
        let mut candidates = Vec::new();
        let mut warnings = Vec::new();
        for r in [Some(mb), dc].into_iter().flatten() {
            match r {
                Ok(c) => candidates.extend(c),
                Err(e) => warnings.push(e),
            }
        }
        if candidates.is_empty()
            && let Some(e) = warnings.first()
        {
            return Err(e.clone());
        }
        Ok(CoverSearch { artist, album, candidates, discogs: token.is_some(), warnings })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Image bytes look like a JPEG or PNG (the archive answers errors as HTML).
pub fn is_image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF]) || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn caa_cover(mbid: &str) -> Result<Vec<u8>, String> {
    let mut r = agent().get(&format!("{CAA}/{mbid}/front-1200")).call().map_err(|e| err("cover.unreachable", e))?;
    match r.status().as_u16() {
        200 => {}
        404 => return Err(err0("cover.no_art")),
        s => return Err(err("cover.http_status", s)),
    }
    r.body_mut().with_config().limit(30 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}

/// The release's primary image in full size (Discogs images need the token too).
fn discogs_cover(id: &str, token: &str) -> Result<Vec<u8>, String> {
    use super::discogs::{Http, UreqHttp, check, parse_release};
    let http = UreqHttp::new();
    let (status, body) = http.get(&format!("/releases/{id}"), &[], token)?;
    let url = parse_release(&check(status, body)?).and_then(|r| r.cover_url).ok_or_else(|| err0("cover.discogs_no_art"))?;
    http.bytes(&url, token)
}

/// Downloads the release's front cover (Cover Art Archive 1200 px, or Discogs' primary image) and writes it into the tracks' tags.
#[tauri::command]
pub async fn cover_apply(source: Source, id: String, track_ids: Vec<i64>, app: AppHandle, lib: State<'_, Library>) -> Result<EditResult, String> {
    let valid = match source {
        Source::Musicbrainz => id.chars().all(|c| c.is_ascii_hexdigit() || c == '-'),
        Source::Discogs => id.chars().all(|c| c.is_ascii_digit()),
    };
    if !valid || id.is_empty() {
        return Err(err0("cover.bad_release"));
    }
    let token = match source {
        Source::Discogs => Some(super::discogs::token(&lib)?),
        Source::Musicbrainz => None,
    };
    let paths = context(&lib, &track_ids)?.paths;
    let label = super::edit::batch_label(&paths.iter().map(PathBuf::from).collect::<Vec<_>>());
    let mut batch = super::safety::Batch::begin(&lib, "cover", &label)?;
    let (result, mut dirs, batch) = tauri::async_runtime::spawn_blocking(move || -> Result<(EditResult, Vec<PathBuf>, super::safety::Batch), String> {
        let bytes = match token {
            Some(token) => discogs_cover(&id, &token)?,
            None => caa_cover(&id)?,
        };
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
            match batch.write(None, &p, "cover", |p| write_tags(p, &TagChanges::default(), &cover)) {
                Ok(()) => {
                    result.written += 1;
                    if let Some(d) = p.parent() {
                        dirs.push(d.to_path_buf());
                    }
                }
                Err(e) => result.failed.push(format!("{name}: {e}")),
            }
        }
        Ok((result, dirs, batch))
    })
    .await
    .map_err(|e| e.to_string())??;
    batch.finish(&lib)?;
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
        assert_eq!(c.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["a1", "c3"]);
        assert!(c.iter().all(|c| c.source == Source::Musicbrainz));
        assert_eq!(c[0].media.as_deref(), Some("CD"));
        assert_eq!(c[0].thumb, "https://coverartarchive.org/release/a1/front-250");
        assert_eq!(c[1].artist, "A & B");
        assert_eq!(c[1].media.as_deref(), Some("2×Vinyl"));
        assert_eq!(c[1].date, None);
    }

    #[test]
    fn discogs_hits_become_candidates() {
        use crate::library::discogs::ReleaseHit;
        let hit = |id, title: &str, thumb: Option<&str>| ReleaseHit {
            id,
            title: title.into(),
            year: Some("2014".into()),
            country: Some("Germany".into()),
            label: None,
            catno: None,
            format: Some("CD, Compilation".into()),
            thumb: thumb.map(String::from),
        };
        let c = discogs_candidates(vec![
            hit(1, "Various - We Came To Dance \u{b7} Indie - Dancefloor Vol. VII", Some("https://i.discogs.com/a.jpg")),
            hit(2, "Kraftwerk (2) - Computerwelt", Some("https://i.discogs.com/b.jpg")),
            hit(3, "No Image", Some("https://st.discogs.com/images/spacer.gif")),
            hit(4, "No Thumb", None),
        ]);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].source, c[0].id.as_str(), c[0].artist.as_str()), (Source::Discogs, "1", "Various"));
        assert_eq!(c[0].title, "We Came To Dance \u{b7} Indie - Dancefloor Vol. VII");
        assert_eq!(c[0].date.as_deref(), Some("2014"));
        assert_eq!((c[1].artist.as_str(), c[1].title.as_str()), ("Kraftwerk", "Computerwelt"));
    }

    #[test]
    fn discogs_query_leaves_out_various_artists() {
        assert_eq!(discogs_query("Various Artists", " We Came To Dance "), "We Came To Dance");
        assert_eq!(discogs_query("Depeche Mode", "Violator"), "Depeche Mode Violator");
    }

    #[test]
    fn image_check() {
        assert!(is_image(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(is_image(b"\x89PNG\r\n\x1a\nxxxx"));
        assert!(!is_image(b"<html>"));
    }
}
