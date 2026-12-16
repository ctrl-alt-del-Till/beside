//! Internet radio: an own list of stations (table `radio_stations`), search in the free
//! radio-browser.info directory, and playback through the normal engine. A station plays as a
//! queue entry with a `radio:<id>.<ext>` path and a negative track id (never counted or scrobbled).

pub mod stream;

use crate::util::url_encode as enc;
use crate::util::now;
use crate::errors::{err, err0};
use crate::library::Library;
use crate::playback::convert::ReplayGain;
use crate::playback::{Command, PlayableTrack, Player};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, State};

pub const EVENT_TITLE: &str = "radio://title";
const API: &str = "https://all.api.radio-browser.info/json";
/// Track ids of stations: below every other id (library ids are positive, opened files small negatives).
const ID_BASE: i64 = -2_000_000_000;

pub fn track_id(station: i64) -> i64 {
    ID_BASE - station
}

pub fn is_radio_track(track_id: i64) -> bool {
    track_id <= ID_BASE
}

fn path_for(station: i64, codec: Option<&str>) -> String {
    let ext = match codec.map(|c| c.to_ascii_uppercase()) {
        Some(c) if c.starts_with("AAC") => "aac",
        Some(c) if c == "OGG" || c == "VORBIS" => "ogg",
        Some(c) if c == "FLAC" => "flac",
        _ => "mp3",
    };
    format!("radio:{station}.{ext}")
}

/// Station id of a `radio:` path.
pub fn station_of(path: &str) -> Option<i64> {
    path.strip_prefix("radio:")?.split('.').next()?.parse().ok()
}

/// Codecs the engine can decode (HE-AAC "AAC+" and HLS cannot).
pub fn supported(codec: Option<&str>, hls: bool) -> bool {
    if hls {
        return false;
    }
    match codec.map(|c| c.trim().to_ascii_uppercase()) {
        None => true,
        Some(c) => matches!(c.as_str(), "" | "MP3" | "AAC" | "OGG" | "VORBIS" | "FLAC" | "UNKNOWN"),
    }
}

// ---------- playing ----------

fn urls() -> &'static Mutex<HashMap<i64, String>> {
    static URLS: OnceLock<Mutex<HashMap<i64, String>>> = OnceLock::new();
    URLS.get_or_init(Default::default)
}

fn titles() -> &'static Mutex<HashMap<i64, String>> {
    static TITLES: OnceLock<Mutex<HashMap<i64, String>>> = OnceLock::new();
    TITLES.get_or_init(Default::default)
}

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Lets streams report their titles to the frontend.
pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TitleEvent {
    track_id: i64,
    title: String,
}

/// Media source for a `radio:` path (see `playback::open_media`).
pub fn open(path: &str) -> Result<stream::RadioSource, String> {
    let station = station_of(path).ok_or_else(|| err0("radio.unknown_station"))?;
    let url = urls().lock().map_err(|e| e.to_string())?.get(&station).cloned().ok_or_else(|| err0("radio.unknown_station"))?;
    let sink: stream::TitleSink = Arc::new(move |title: String| {
        if let Ok(mut t) = titles().lock() {
            t.insert(station, title.clone());
        }
        if let Some(app) = APP.get() {
            let _ = app.emit(EVENT_TITLE, TitleEvent { track_id: track_id(station), title });
        }
    });
    stream::RadioSource::open(&url, Some(sink))
}

// ---------- stations ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    pub url: String,
    pub uuid: Option<String>,
    pub homepage: Option<String>,
    pub country: Option<String>,
    pub tags: Option<String>,
    pub codec: Option<String>,
    pub bitrate: Option<i64>,
    /// Cover cache key of the logo.
    #[serde(default)]
    pub logo: Option<String>,
}

fn station_from_row(r: &rusqlite::Row) -> rusqlite::Result<Station> {
    Ok(Station {
        id: r.get(0)?,
        name: r.get(1)?,
        url: r.get(2)?,
        uuid: r.get(3)?,
        homepage: r.get(4)?,
        country: r.get(5)?,
        tags: r.get(6)?,
        codec: r.get(7)?,
        bitrate: r.get(8)?,
        logo: r.get(9)?,
    })
}

const COLUMNS: &str = "id, name, url, uuid, homepage, country, tags, codec, bitrate, logo";

pub fn list(conn: &Connection) -> rusqlite::Result<Vec<Station>> {
    conn.prepare_cached(&format!("SELECT {COLUMNS} FROM radio_stations ORDER BY position, name COLLATE NOCASE"))?
        .query_map([], station_from_row)?
        .collect()
}

pub fn get(conn: &Connection, id: i64) -> rusqlite::Result<Option<Station>> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM radio_stations WHERE id = ?1"), [id], station_from_row).optional()
}

/// Adds a station (a directory station only once). Returns its id.
pub fn insert(conn: &Connection, s: &Station, logo: Option<&str>, now: i64) -> rusqlite::Result<i64> {
    if let Some(uuid) = &s.uuid
        && let Some(id) = conn.query_row("SELECT id FROM radio_stations WHERE uuid = ?1", [uuid], |r| r.get(0)).optional()?
    {
        return Ok(id);
    }
    let position: i64 = conn.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM radio_stations", [], |r| r.get(0))?;
    conn.execute(
        "INSERT INTO radio_stations (name, url, uuid, homepage, country, tags, codec, bitrate, logo, position, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![s.name.trim(), s.url.trim(), s.uuid, s.homepage, s.country, s.tags, s.codec, s.bitrate, logo, position, now],
    )?;
    Ok(conn.last_insert_rowid())
}

// ---------- directory search ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    #[serde(flatten)]
    pub station: Station,
    /// Logo address (shown only after adding, via the cache).
    pub favicon: Option<String>,
    pub votes: i64,
    pub supported: bool,
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

pub fn parse_search(v: &Value) -> Vec<SearchHit> {
    let Some(list) = v.as_array() else { return Vec::new() };
    let mut seen = std::collections::HashSet::new();
    list.iter()
        .filter_map(|s| {
            let url = text(s, "url_resolved").or_else(|| text(s, "url"))?;
            let name = text(s, "name")?;
            if !seen.insert(url.to_ascii_lowercase()) {
                return None;
            }
            let codec = text(s, "codec");
            let hls = s.get("hls").and_then(Value::as_i64) == Some(1);
            let tags = text(s, "tags").map(|t| t.split(',').map(str::trim).filter(|x| !x.is_empty()).take(4).collect::<Vec<_>>().join(", "));
            Some(SearchHit {
                supported: supported(codec.as_deref(), hls),
                favicon: text(s, "favicon"),
                votes: s.get("votes").and_then(Value::as_i64).unwrap_or(0),
                station: Station {
                    id: 0,
                    name,
                    url,
                    uuid: text(s, "stationuuid"),
                    homepage: text(s, "homepage"),
                    country: text(s, "countrycode"),
                    tags,
                    codec,
                    bitrate: s.get("bitrate").and_then(Value::as_i64).filter(|&b| b > 0),
                    logo: None,
                },
            })
        })
        .collect()
}

fn agent(timeout: u64) -> ureq::Agent {
    crate::util::http_agent(timeout)
}


pub fn search_url(query: &str, tag: Option<&str>, country: Option<&str>) -> String {
    let mut url = format!("{API}/stations/search?limit=80&hidebroken=true&order=votes&reverse=true");
    if !query.trim().is_empty() {
        url.push_str(&format!("&name={}", enc(query.trim())));
    }
    if let Some(t) = tag.map(str::trim).filter(|t| !t.is_empty()) {
        url.push_str(&format!("&tag={}", enc(&t.to_lowercase())));
    }
    if let Some(c) = country.map(str::trim).filter(|c| c.len() == 2) {
        url.push_str(&format!("&countrycode={}", enc(&c.to_uppercase())));
    }
    url
}


// ---------- commands ----------

#[tauri::command]
pub fn radio_list(lib: State<'_, Library>) -> Result<Vec<Station>, String> {
    lib.with_conn(list)
}

#[tauri::command]
pub async fn radio_search(query: String, tag: Option<String>, country: Option<String>) -> Result<Vec<SearchHit>, String> {
    let url = search_url(&query, tag.as_deref(), country.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        let mut r = agent(20).get(&url).header("Accept", "application/json").call().map_err(|e| err("radio.directory_unreachable", e))?;
        let status = r.status().as_u16();
        if status != 200 {
            return Err(err("radio.directory_status", status));
        }
        let body = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        Ok(parse_search(&v))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Downloads a logo into the cover cache (small images only); None if anything fails.
fn fetch_logo(url: &str, cover_dir: &std::path::Path) -> Option<String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    let mut r = agent(8).get(url).call().ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    let bytes = r.body_mut().with_config().limit(1024 * 1024).read_to_vec().ok()?;
    crate::library::covers::store(cover_dir, &bytes).ok()
}

/// Adds a station from the directory or typed in by hand (name + address).
#[tauri::command]
pub async fn radio_add(station: Station, favicon: Option<String>, lib: State<'_, Library>) -> Result<Station, String> {
    let url = station.url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(err0("radio.bad_url"));
    }
    if station.name.trim().is_empty() {
        return Err(err0("radio.no_name"));
    }
    let cover_dir = lib.cover_dir.clone();
    let logo = match favicon {
        Some(f) => tauri::async_runtime::spawn_blocking(move || fetch_logo(&f, &cover_dir)).await.ok().flatten(),
        None => None,
    };
    let id = lib.with_conn(|c| insert(c, &station, logo.as_deref(), now()))?;
    lib.with_conn(|c| get(c, id))?.ok_or_else(|| err0("radio.unknown_station"))
}

/// Removes a station; its logo goes too, unless another station or an album uses the same image.
#[tauri::command]
pub fn radio_remove(id: i64, lib: State<'_, Library>) -> Result<(), String> {
    let orphan = lib.with_conn(|c| {
        let logo: Option<String> = c.query_row("SELECT logo FROM radio_stations WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten();
        c.execute("DELETE FROM radio_stations WHERE id = ?1", [id])?;
        let Some(logo) = logo else { return Ok(None) };
        let used: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM radio_stations WHERE logo = ?1) OR EXISTS(SELECT 1 FROM albums WHERE cover_path = ?1)",
            [&logo],
            |r| r.get(0),
        )?;
        Ok((!used).then_some(logo))
    })?;
    if let Some(key) = orphan.filter(|k| crate::library::covers::is_valid_file_name(&format!("{k}_l.jpg"))) {
        crate::library::covers::remove(&lib.cover_dir, &key);
    }
    Ok(())
}

#[tauri::command]
pub fn radio_rename(id: i64, name: String, lib: State<'_, Library>) -> Result<(), String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(err0("radio.no_name"));
    }
    lib.with_conn(|c| c.execute("UPDATE radio_stations SET name = ?2 WHERE id = ?1", params![id, name]).map(|_| ()))
}

/// Plays a station (replaces the queue).
#[tauri::command]
pub fn radio_play(id: i64, lib: State<'_, Library>, player: State<'_, Player>) -> Result<(), String> {
    let s = lib.with_conn(|c| get(c, id))?.ok_or_else(|| err0("radio.unknown_station"))?;
    urls().lock().map_err(|e| e.to_string())?.insert(id, s.url.clone());
    if let Ok(mut t) = titles().lock() {
        t.remove(&id);
    }
    lib.with_conn(|c| c.execute("UPDATE radio_stations SET last_played_at = ?2 WHERE id = ?1", params![id, now()]).map(|_| ()))?;
    let track = PlayableTrack {
        id: track_id(id),
        path: path_for(id, s.codec.as_deref()),
        title: s.name.clone(),
        artist: s.tags.clone().unwrap_or_default(),
        album: String::new(),
        album_id: None,
        duration_ms: 0,
        format: s.codec.clone().unwrap_or_default(),
        sample_rate: None,
        bit_depth: None,
        cover: s.logo.clone(),
        explicit: false,
        automix: false,
        live: true,
        replay_gain: ReplayGain::default(),
        fallback: None,
    };
    player.send(Command::Play { tracks: vec![track], start: 0 });
    // radio-browser counts clicks for its popularity ranking (as its API asks); errors don't matter.
    if let Some(uuid) = s.uuid {
        std::thread::spawn(move || {
            let _ = agent(8).get(&format!("{API}/url/{}", enc(&uuid))).call();
        });
    }
    Ok(())
}

/// Last "StreamTitle" of a playing station (for a view opened mid-song).
#[tauri::command]
pub fn radio_now_title(track_id: i64) -> Option<String> {
    titles().lock().ok()?.get(&(ID_BASE - track_id)).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ids_and_paths() {
        assert!(is_radio_track(track_id(1)));
        assert!(!is_radio_track(-5));
        assert_eq!(path_for(7, Some("AAC")), "radio:7.aac");
        assert_eq!(path_for(7, None), "radio:7.mp3");
        assert_eq!(station_of("radio:7.aac"), Some(7));
        assert_eq!(station_of("C:/x.mp3"), None);
    }

    #[test]
    fn codecs() {
        assert!(supported(Some("MP3"), false));
        assert!(supported(Some("aac"), false));
        assert!(!supported(Some("AAC+"), false));
        assert!(!supported(Some("MP3"), true));
        assert!(supported(None, false));
    }

    #[test]
    fn parses_directory_results() {
        let v = json!([
            {"stationuuid": "u1", "name": " Radio Eins ", "url": "http://a/x.pls", "url_resolved": "http://a/stream", "codec": "MP3", "bitrate": 128,
             "countrycode": "DE", "tags": "pop,rock, indie,news,talk", "favicon": "https://a/logo.png", "votes": 12, "hls": 0},
            {"stationuuid": "u2", "name": "Same", "url_resolved": "HTTP://A/STREAM"},
            {"stationuuid": "u3", "name": "HE", "url_resolved": "http://b", "codec": "AAC+", "bitrate": 0},
            {"stationuuid": "u4", "url_resolved": "http://c"}
        ]);
        let hits = parse_search(&v);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].station.name, "Radio Eins");
        assert_eq!(hits[0].station.url, "http://a/stream");
        assert_eq!(hits[0].station.tags.as_deref(), Some("pop, rock, indie, news"));
        assert!(hits[0].supported && !hits[1].supported);
        assert_eq!(hits[1].station.bitrate, None);
    }

    #[test]
    fn search_url_parts() {
        let u = search_url("eins live", Some("Rock"), Some("de"));
        assert!(u.contains("&name=eins%20live&tag=rock&countrycode=DE"), "{u}");
        assert!(!search_url("", None, Some("xyz")).contains("countrycode"));
    }

    #[test]
    fn stations_are_stored_once_per_directory_entry() {
        let conn = crate::db::open_in_memory().unwrap();
        let s = Station {
            id: 0,
            name: "A".into(),
            url: "http://a".into(),
            uuid: Some("u".into()),
            homepage: None,
            country: None,
            tags: None,
            codec: Some("MP3".into()),
            bitrate: None,
            logo: None,
        };
        let a = insert(&conn, &s, None, 1).unwrap();
        assert_eq!(insert(&conn, &s, None, 2).unwrap(), a);
        let b = insert(&conn, &Station { uuid: None, name: "B".into(), ..s.clone() }, Some("k"), 3).unwrap();
        let all = list(&conn).unwrap();
        assert_eq!(all.iter().map(|s| s.id).collect::<Vec<_>>(), vec![a, b]);
        assert_eq!(all[1].logo.as_deref(), Some("k"));
    }
}
