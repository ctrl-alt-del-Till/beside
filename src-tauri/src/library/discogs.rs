//! Discogs: personal-token sign-in, release search, mapping a release onto the files and
//! proposals for the tag editor. Nothing is written here without the user's confirmation;
//! writing goes through `tag_writer` (see `discogs_apply`).

use super::edit::EditResult;
use super::scanner::Scope;
use super::tag_writer::{CoverChange, TagChanges, write_tags};
use super::Library;
use crate::errors::{err, err0};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

const API: &str = "https://api.discogs.com";
use crate::USER_AGENT;
const SETTING_ACCOUNT: &str = "discogs.account";

// ---------- HTTP ----------

pub trait Http: Send + Sync {
    /// GET on the API with the user's token. Returns (status, body).
    fn get(&self, path: &str, query: &[(&str, String)], token: &str) -> Result<(u16, String), String>;
    /// Downloads an image (Discogs image URLs also need the token).
    fn bytes(&self, url: &str, token: &str) -> Result<Vec<u8>, String>;
}

pub struct UreqHttp(ureq::Agent);

impl UreqHttp {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .user_agent(USER_AGENT)
            .build()
            .into();
        Self(agent)
    }
}

impl Http for UreqHttp {
    fn get(&self, path: &str, query: &[(&str, String)], token: &str) -> Result<(u16, String), String> {
        let mut req = self.0.get(format!("{API}{path}")).header("Authorization", format!("Discogs token={token}"));
        for (k, v) in query {
            req = req.query(*k, v);
        }
        let mut r = req.call().map_err(|e| err("discogs.unreachable", e))?;
        let status = r.status().as_u16();
        Ok((status, r.body_mut().read_to_string().map_err(|e| e.to_string())?))
    }

    fn bytes(&self, url: &str, token: &str) -> Result<Vec<u8>, String> {
        if !url.starts_with("https://") {
            return Err(err0("discogs.bad_image"));
        }
        let mut req = self.0.get(url);
        // The token goes to Discogs only, never to another host an API answer might name.
        if is_discogs_host(url) {
            req = req.header("Authorization", format!("Discogs token={token}"));
        }
        let mut r = req.call().map_err(|e| err("discogs.unreachable", e))?;
        if r.status().as_u16() != 200 {
            return Err(err("discogs.http_status", r.status().as_u16()));
        }
        r.body_mut().with_config().limit(20 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
    }
}

/// `https://discogs.com/…` or `https://<sub>.discogs.com/…` (no user info, any port).
pub fn is_discogs_host(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = authority.split(':').next().unwrap_or("").to_ascii_lowercase();
    host == "discogs.com" || host.ends_with(".discogs.com")
}

pub(crate) fn check(status: u16, body: String) -> Result<Value, String> {
    match status {
        200 => serde_json::from_str(&body).map_err(|e| e.to_string()),
        401 | 403 => Err(err0("discogs.invalid_token")),
        404 => Err(err0("discogs.not_found")),
        429 => Err(err0("discogs.rate_limited")),
        s => Err(err("discogs.http_status", s)),
    }
}

// ---------- Parsing (pure, tested) ----------

/// "Kraftwerk (2)" → "Kraftwerk", "Depeche Mode*" → "Depeche Mode" (Discogs disambiguation marks).
pub fn clean_name(name: &str) -> String {
    let s = name.trim().trim_end_matches('*').trim_end();
    if let Some(open) = s.rfind(" (")
        && s.ends_with(')')
        && s[open + 2..s.len() - 1].chars().all(|c| c.is_ascii_digit())
    {
        return s[..open].to_string();
    }
    s.to_string()
}

/// Artists of a release or track joined as Discogs shows them ("A & B", "A feat. B").
fn join_artists(v: Option<&Value>) -> Option<String> {
    let list = v?.as_array()?;
    let mut out = String::new();
    for (i, a) in list.iter().enumerate() {
        let anv = a.get("anv").and_then(Value::as_str).filter(|s| !s.is_empty());
        let name = anv.or_else(|| a.get("name").and_then(Value::as_str))?;
        out.push_str(&clean_name(name));
        let join = a.get("join").and_then(Value::as_str).unwrap_or("").trim();
        if i + 1 < list.len() {
            match join {
                "" | "," => out.push_str(if join == "," { ", " } else { " & " }),
                j => {
                    out.push(' ');
                    out.push_str(j);
                    out.push(' ');
                }
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseHit {
    pub id: u64,
    pub title: String,
    pub year: Option<String>,
    pub country: Option<String>,
    pub label: Option<String>,
    pub catno: Option<String>,
    pub format: Option<String>,
    pub thumb: Option<String>,
}

pub fn parse_search(v: &Value) -> Vec<ReleaseHit> {
    let s = |h: &Value, k: &str| h.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let first = |h: &Value, k: &str| h.get(k).and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str).map(String::from);
    v.get("results")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|h| {
                    Some(ReleaseHit {
                        id: h.get("id")?.as_u64()?,
                        title: s(h, "title")?,
                        year: s(h, "year"),
                        country: s(h, "country"),
                        label: first(h, "label").map(|l| clean_name(&l)),
                        catno: s(h, "catno"),
                        format: h.get("format").and_then(Value::as_array).map(|f| {
                            f.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
                        }),
                        thumb: s(h, "thumb"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseTrack {
    pub position: String,
    pub title: String,
    pub artist: Option<String>,
    pub duration_s: Option<u32>,
    pub disc: u32,
    /// Running number within the disc (vinyl "A1, A2, B1" becomes 1, 2, 3).
    pub number: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub id: u64,
    pub artist: String,
    pub title: String,
    pub year: Option<u32>,
    pub genres: Vec<String>,
    pub styles: Vec<String>,
    pub label: Option<String>,
    pub catno: Option<String>,
    pub country: Option<String>,
    pub cover_url: Option<String>,
    pub thumb: Option<String>,
    pub tracks: Vec<ReleaseTrack>,
}

/// Disc of a Discogs position: "2-3", "CD2-3", "2.3" → 2; "A1", "3" → 1.
fn disc_of(position: &str) -> u32 {
    let p = position.trim();
    if let Some(i) = p.find(['-', '.']) {
        let digits: String = p[..i].chars().filter(char::is_ascii_digit).collect();
        if let Ok(d) = digits.parse::<u32>()
            && d > 0
        {
            return d;
        }
    }
    1
}

/// "3:45" or "1:02:03" in seconds.
fn parse_duration(s: &str) -> Option<u32> {
    let parts: Vec<u32> = s.trim().split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    match parts.as_slice() {
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

pub fn parse_release(v: &Value) -> Option<Release> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let list = |k: &str| -> Vec<String> {
        v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default()
    };
    let label = v.get("labels").and_then(Value::as_array).and_then(|l| l.first());
    let images = v.get("images").and_then(Value::as_array);
    let image = images.and_then(|imgs| {
        imgs.iter().find(|i| i.get("type").and_then(Value::as_str) == Some("primary")).or_else(|| imgs.first())
    });
    let mut per_disc: std::collections::HashMap<u32, u32> = Default::default();
    let tracks = v
        .get("tracklist")
        .and_then(Value::as_array)
        .map(|tl| {
            tl.iter()
                .filter(|t| t.get("type_").and_then(Value::as_str).unwrap_or("track") == "track")
                .filter_map(|t| {
                    let position = t.get("position").and_then(Value::as_str).unwrap_or("").to_string();
                    let disc = disc_of(&position);
                    let n = per_disc.entry(disc).or_insert(0);
                    *n += 1;
                    Some(ReleaseTrack {
                        title: t.get("title").and_then(Value::as_str)?.trim().to_string(),
                        artist: join_artists(t.get("artists")),
                        duration_s: t.get("duration").and_then(Value::as_str).and_then(parse_duration),
                        disc,
                        number: *n,
                        position,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Release {
        id: v.get("id")?.as_u64()?,
        artist: join_artists(v.get("artists")).unwrap_or_default(),
        title: s("title")?,
        year: v.get("year").and_then(Value::as_u64).filter(|&y| y > 0).map(|y| y as u32),
        genres: list("genres"),
        styles: list("styles"),
        label: label.and_then(|l| l.get("name")).and_then(Value::as_str).map(clean_name),
        catno: label.and_then(|l| l.get("catno")).and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty() && *c != "none").map(String::from),
        country: s("country"),
        cover_url: image.and_then(|i| i.get("uri")).and_then(Value::as_str).map(String::from),
        thumb: image.and_then(|i| i.get("uri150")).and_then(Value::as_str).map(String::from),
        tracks,
    })
}

// ---------- Mapping (pure, tested) ----------

/// The genre is a single value (some players read only one): the first style, else the first genre.
pub fn genre_of(r: &Release) -> Option<String> {
    r.styles.first().or(r.genres.first()).cloned()
}

/// Further styles go into the comment, "; "-separated with a closing ";", without duplicates:
/// "DJ; Label XY; tanzbar" + ["Synth-pop"] → "DJ; Label XY; tanzbar; Synth-pop;".
/// `None` if nothing would change.
pub fn merge_comment(current: Option<&str>, extra: &[String]) -> Option<String> {
    let cur = current.unwrap_or("").trim();
    let mut tokens: Vec<String> = cur.split(';').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
    let mut added = false;
    for s in extra {
        let s = s.trim();
        if !s.is_empty() && !tokens.iter().any(|t| t.eq_ignore_ascii_case(s)) {
            tokens.push(s.to_string());
            added = true;
        }
    }
    added.then(|| format!("{};", tokens.join("; ")))
}

#[derive(Debug, Clone)]
pub struct FileTrack {
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub title: String,
}

fn norm(s: &str) -> String {
    crate::library::search::fold(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Which release track belongs to which file. Same count: in album order. Otherwise by
/// title, then by disc/number, each release track used once.
pub fn match_tracks(files: &[FileTrack], tracks: &[ReleaseTrack]) -> Vec<Option<usize>> {
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by_key(|&i| (files[i].disc.unwrap_or(1), files[i].number.unwrap_or(u32::MAX), files[i].title.clone()));
    let mut out = vec![None; files.len()];
    if files.len() == tracks.len() {
        for (k, &i) in order.iter().enumerate() {
            out[i] = Some(k);
        }
        return out;
    }
    let mut used = vec![false; tracks.len()];
    for &i in &order {
        let f = &files[i];
        let title = norm(&f.title);
        let by_title = tracks.iter().enumerate().find(|(j, t)| !used[*j] && !title.is_empty() && norm(&t.title) == title);
        let by_pos = || {
            tracks.iter().enumerate().find(|(j, t)| {
                !used[*j] && Some(t.number) == f.number && t.disc == f.disc.unwrap_or(1)
            })
        };
        if let Some((j, _)) = by_title.or_else(by_pos) {
            used[j] = true;
            out[i] = Some(j);
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldChange {
    /// TagChanges key: title, artist, albumArtist, album, genre, year, trackNo, discNo, comment,
    /// label, catalogNumber, country.
    pub field: &'static str,
    pub current: String,
    pub new: String,
}

pub struct Current {
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub genre: String,
    pub year: String,
    pub track_no: String,
    pub disc_no: String,
    pub comment: String,
    pub label: String,
    pub catalog_number: String,
    pub country: String,
}

/// Every field Discogs could fill for one file, with the current value. Unchanged fields are left out.
pub fn changes_for(cur: &Current, r: &Release, t: Option<&ReleaseTrack>) -> Vec<FieldChange> {
    let mut out = Vec::new();
    let mut push = |field: &'static str, current: &str, new: Option<String>| {
        if let Some(new) = new.map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
            && new != current.trim()
        {
            out.push(FieldChange { field, current: current.trim().to_string(), new });
        }
    };
    let multi_disc = r.tracks.iter().any(|t| t.disc > 1);
    if let Some(t) = t {
        push("title", &cur.title, Some(t.title.clone()));
        push("artist", &cur.artist, t.artist.clone().or_else(|| Some(r.artist.clone())));
        push("trackNo", &cur.track_no, Some(t.number.to_string()));
        if multi_disc {
            push("discNo", &cur.disc_no, Some(t.disc.to_string()));
        }
    }
    push("album", &cur.album, Some(r.title.clone()));
    push("albumArtist", &cur.album_artist, Some(r.artist.clone()));
    push("year", &cur.year, r.year.map(|y| y.to_string()));
    let genre = genre_of(r);
    push("genre", &cur.genre, genre.clone());
    // Further styles (not the coarse genres) are appended to the comment.
    let extra: Vec<String> = r.styles.iter().filter(|s| Some(*s) != genre.as_ref()).cloned().collect();
    push("comment", &cur.comment, merge_comment(Some(&cur.comment), &extra));
    push("label", &cur.label, r.label.clone());
    push("catalogNumber", &cur.catalog_number, r.catno.clone());
    push("country", &cur.country, r.country.clone());
    out
}

// ---------- Account ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Account {
    user: String,
    token: String,
}

fn account(lib: &Library) -> Option<Account> {
    lib.setting(SETTING_ACCOUNT).and_then(|s| serde_json::from_str(&s).ok())
}

pub(crate) fn token(lib: &Library) -> Result<String, String> {
    account(lib).map(|a| a.token).ok_or_else(|| err0("discogs.not_connected"))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscogsStatus {
    pub user: Option<String>,
}

#[tauri::command]
pub fn discogs_status(lib: State<'_, Library>) -> DiscogsStatus {
    DiscogsStatus { user: account(&lib).map(|a| a.user) }
}

/// Checks the token (GET /oauth/identity) and stores it.
#[tauri::command]
pub async fn discogs_connect(token: String, lib: State<'_, Library>) -> Result<DiscogsStatus, String> {
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err(err0("discogs.token_missing"));
    }
    let t = token.clone();
    let v = tauri::async_runtime::spawn_blocking(move || {
        let (status, body) = UreqHttp::new().get("/oauth/identity", &[], &t)?;
        check(status, body)
    })
    .await
    .map_err(|e| e.to_string())??;
    let user = v.get("username").and_then(Value::as_str).ok_or_else(|| err0("discogs.invalid_token"))?.to_string();
    let acc = Account { user: user.clone(), token };
    lib.set_setting(SETTING_ACCOUNT, &serde_json::to_string(&acc).map_err(|e| e.to_string())?)?;
    Ok(DiscogsStatus { user: Some(user) })
}

#[tauri::command]
pub fn discogs_disconnect(lib: State<'_, Library>) -> Result<DiscogsStatus, String> {
    lib.set_setting(SETTING_ACCOUNT, "")?;
    Ok(DiscogsStatus { user: None })
}

// ---------- Search, proposal, apply ----------

struct TrackRef {
    id: i64,
    path: PathBuf,
    title: String,
    artist: String,
    album_artist: String,
    album: String,
    disc: Option<u32>,
    number: Option<u32>,
    year: Option<u32>,
    genre: Option<String>,
    comment: Option<String>,
}

fn tracks(lib: &Library, ids: &[i64]) -> Result<Vec<TrackRef>, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare_cached(
            "SELECT path, title, artist, album_artist, album, disc_no, track_no, year, genre, comment
             FROM tracks WHERE id = ?1",
        )
        .map_err(|e| e.to_string())?;
    Ok(ids
        .iter()
        .filter_map(|&id| {
            stmt.query_row([id], |r| {
                Ok(TrackRef {
                    id,
                    path: PathBuf::from(r.get::<_, String>(0)?),
                    title: r.get(1)?,
                    artist: r.get(2)?,
                    album_artist: r.get(3)?,
                    album: r.get(4)?,
                    disc: r.get(5)?,
                    number: r.get(6)?,
                    year: r.get(7)?,
                    genre: r.get(8)?,
                    comment: r.get(9)?,
                })
            })
            .ok()
        })
        .collect::<Vec<TrackRef>>())
    .and_then(|list| {
        // Tags are written into the files; Navidrome songs have none here.
        if list.iter().any(|t| crate::navidrome::is_remote(&t.path.to_string_lossy())) {
            Err(crate::errors::err0("navidrome.read_only"))
        } else {
            Ok(list)
        }
    })
}

/// A DISCOGS_RELEASE_ID already in the file (ID3v2 TXXX or Vorbis comment).
fn release_id_in_file(path: &std::path::Path) -> Option<u64> {
    use lofty::config::ParseOptions;
    use lofty::file::{AudioFile, FileType};
    let mut f = std::fs::File::open(path).ok()?;
    let opts = ParseOptions::new().read_properties(false);
    let raw: Option<String> = match FileType::from_path(path)? {
        FileType::Mpeg => lofty::mpeg::MpegFile::read_from(&mut f, opts).ok()?.id3v2()?.get_user_text("DISCOGS_RELEASE_ID").map(String::from),
        FileType::Wav => lofty::iff::wav::WavFile::read_from(&mut f, opts).ok()?.id3v2()?.get_user_text("DISCOGS_RELEASE_ID").map(String::from),
        FileType::Flac => lofty::flac::FlacFile::read_from(&mut f, opts).ok()?.vorbis_comments()?.get("DISCOGS_RELEASE_ID").map(String::from),
        _ => None,
    };
    raw?.trim().parse().ok()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    /// Release ID found in the files, if any (loaded directly by the dialog).
    pub release_id: Option<u64>,
    pub query: String,
    pub hits: Vec<ReleaseHit>,
}

/// Searches releases for the tracks (album artist + album), or for a query typed by the user.
#[tauri::command]
pub async fn discogs_search(track_ids: Vec<i64>, query: Option<String>, lib: State<'_, Library>) -> Result<SearchResult, String> {
    let token = token(&lib)?;
    let list = tracks(&lib, &track_ids)?;
    tauri::async_runtime::spawn_blocking(move || {
        let release_id = if query.is_none() { list.iter().take(3).find_map(|t| release_id_in_file(&t.path)) } else { None };
        let first = list.first();
        let artist = first.map(|t| if t.album_artist.is_empty() { t.artist.clone() } else { t.album_artist.clone() }).unwrap_or_default();
        let album = first.map(|t| if t.album.is_empty() { t.title.clone() } else { t.album.clone() }).unwrap_or_default();
        let q = query.map(|q| q.trim().to_string()).filter(|q| !q.is_empty()).unwrap_or_else(|| format!("{artist} {album}").trim().to_string());
        let (status, body) = UreqHttp::new().get(
            "/database/search",
            &[("type", "release".into()), ("q", q.clone()), ("per_page", "15".into())],
            &token,
        )?;
        let hits = parse_search(&check(status, body)?);
        Ok(SearchResult { release_id, query: q, hits })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackProposal {
    pub track_id: i64,
    /// Index into `release.tracks`, if a release track was found for this file.
    pub matched: Option<usize>,
    pub changes: Vec<FieldChange>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub release: Release,
    pub tracks: Vec<TrackProposal>,
    /// The files already have a front cover.
    pub has_cover: bool,
}

fn file_extras(path: &std::path::Path) -> (String, String, String, bool) {
    use lofty::file::TaggedFileExt;
    use lofty::picture::PictureType;
    use lofty::tag::ItemKey;
    let Ok(file) = lofty::read_from_path(path) else { return Default::default() };
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else { return Default::default() };
    let get = |k| tag.get_string(k).unwrap_or("").to_string();
    let cover = tag.pictures().iter().any(|p| p.pic_type() == PictureType::CoverFront);
    (get(ItemKey::Label), get(ItemKey::CatalogNumber), get(ItemKey::ReleaseCountry), cover)
}

/// Loads a release and works out, file by file, what would change.
#[tauri::command]
pub async fn discogs_proposal(release_id: u64, track_ids: Vec<i64>, lib: State<'_, Library>) -> Result<Proposal, String> {
    let token = token(&lib)?;
    let list = tracks(&lib, &track_ids)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (status, body) = UreqHttp::new().get(&format!("/releases/{release_id}"), &[], &token)?;
        let release = parse_release(&check(status, body)?).ok_or_else(|| err0("discogs.bad_response"))?;
        let files: Vec<FileTrack> = list
            .iter()
            .map(|t| FileTrack { disc: t.disc, number: t.number, title: t.title.clone() })
            .collect();
        let matches = match_tracks(&files, &release.tracks);
        let mut has_cover = !list.is_empty();
        let tracks = list
            .iter()
            .zip(matches)
            .map(|(t, m)| {
                let (label, catalog_number, country, cover) = file_extras(&t.path);
                has_cover &= cover;
                let cur = Current {
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    album_artist: t.album_artist.clone(),
                    album: t.album.clone(),
                    genre: t.genre.clone().unwrap_or_default(),
                    year: t.year.map(|y| y.to_string()).unwrap_or_default(),
                    track_no: t.number.map(|n| n.to_string()).unwrap_or_default(),
                    disc_no: t.disc.map(|n| n.to_string()).unwrap_or_default(),
                    comment: t.comment.clone().unwrap_or_default(),
                    label,
                    catalog_number,
                    country,
                };
                TrackProposal { track_id: t.id, matched: m, changes: changes_for(&cur, &release, m.map(|i| &release.tracks[i])) }
            })
            .collect();
        Ok(Proposal { release, tracks, has_cover })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyItem {
    pub track_id: i64,
    pub changes: TagChanges,
}

/// Writes the confirmed changes (and optionally the release cover) into the files.
#[tauri::command]
pub async fn discogs_apply(
    items: Vec<ApplyItem>,
    cover_url: Option<String>,
    app: AppHandle,
    lib: State<'_, Library>,
) -> Result<EditResult, String> {
    let token = token(&lib)?;
    let ids: Vec<i64> = items.iter().map(|i| i.track_id).collect();
    let refs = tracks(&lib, &ids)?;
    let paths: Vec<PathBuf> = refs.iter().map(|t| t.path.clone()).collect();
    let mut batch = super::safety::Batch::begin(&lib, "discogs", &super::edit::batch_label(&paths))?;
    let (result, dirs, batch) = tauri::async_runtime::spawn_blocking(move || -> Result<(EditResult, Vec<PathBuf>, super::safety::Batch), String> {
        let cover = match cover_url {
            Some(url) => CoverChange::Set(UreqHttp::new().bytes(&url, &token)?),
            None => CoverChange::Keep,
        };
        let mut result = EditResult { written: 0, failed: Vec::new() };
        let mut dirs = Vec::new();
        for item in &items {
            let Some(t) = refs.iter().find(|t| t.id == item.track_id) else { continue };
            if item.changes.is_empty() && cover == CoverChange::Keep {
                continue;
            }
            let summary = item.changes.summary(&cover);
            match batch.write(Some(t.id), &t.path, &summary, |p| write_tags(p, &item.changes, &cover)) {
                Ok(()) => {
                    result.written += 1;
                    if let Some(d) = t.path.parent() {
                        dirs.push(d.to_path_buf());
                    }
                }
                Err(e) => {
                    let name = t.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    result.failed.push(format!("{name}: {e}"));
                }
            }
        }
        Ok((result, dirs, batch))
    })
    .await
    .map_err(|e| e.to_string())??;
    batch.finish(&lib)?;
    if !dirs.is_empty() {
        app.state::<Library>().request_scan(app.clone(), Scope::Subtrees(dirs));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    #[test]
    fn token_only_for_discogs_hosts() {
        assert!(is_discogs_host("https://i.discogs.com/abc.jpg"));
        assert!(is_discogs_host("https://api.discogs.com:443/x"));
        assert!(!is_discogs_host("https://evil.example/discogs.com.jpg"));
        assert!(!is_discogs_host("https://discogs.com.evil.example/x"));
        assert!(!is_discogs_host("https://i.discogs.com@evil.example/x"));
        assert!(!is_discogs_host("http://i.discogs.com/x"));
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn cleans_discogs_names() {
        assert_eq!(clean_name("Kraftwerk (2)"), "Kraftwerk");
        assert_eq!(clean_name("Depeche Mode*"), "Depeche Mode");
        assert_eq!(clean_name("Front 242"), "Front 242");
        assert_eq!(clean_name("Sounds (Of Tomorrow)"), "Sounds (Of Tomorrow)");
    }

    #[test]
    fn merges_styles_into_the_comment() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(merge_comment(Some("DJ; Label XY; tanzbar"), &s(&["Synth-pop"])).as_deref(), Some("DJ; Label XY; tanzbar; Synth-pop;"));
        assert_eq!(merge_comment(Some("DJ; DJ-EBM; SW;"), &s(&["Synth-pop", "EBM"])).as_deref(), Some("DJ; DJ-EBM; SW; Synth-pop; EBM;"));
        assert_eq!(merge_comment(None, &s(&["EBM"])).as_deref(), Some("EBM;"));
        // Already there (case-insensitive) or nothing to add: no change.
        assert_eq!(merge_comment(Some("DJ; synth-pop;"), &s(&["Synth-pop"])), None);
        assert_eq!(merge_comment(Some("DJ;"), &[]), None);
    }

    fn release_json() -> Value {
        json!({
            "id": 404108,
            "title": "Flesh",
            "year": 1986,
            "country": "Belgium",
            "artists": [{"name": "A Split-Second", "anv": "", "join": ""}],
            "genres": ["Electronic"],
            "styles": ["EBM", "New Beat", "Industrial"],
            "labels": [{"name": "Antler (2)", "catno": "Antler 060"}],
            "images": [{"type": "secondary", "uri": "https://i.discogs.com/b.jpg"}, {"type": "primary", "uri": "https://i.discogs.com/a.jpg", "uri150": "https://i.discogs.com/a150.jpg"}],
            "tracklist": [
                {"position": "", "type_": "heading", "title": "Side A"},
                {"position": "A1", "type_": "track", "title": "Flesh", "duration": "5:40"},
                {"position": "A2", "type_": "track", "title": "Flesh (Instrumental)", "duration": ""},
                {"position": "B1", "type_": "track", "title": "Rigor Mortis", "duration": "4:10",
                 "artists": [{"name": "A Split-Second", "anv": "", "join": "feat."}, {"name": "Guest (3)", "anv": "", "join": ""}]}
            ]
        })
    }

    #[test]
    fn parses_a_release() {
        let r = parse_release(&release_json()).unwrap();
        assert_eq!((r.artist.as_str(), r.title.as_str(), r.year), ("A Split-Second", "Flesh", Some(1986)));
        assert_eq!(r.label.as_deref(), Some("Antler"));
        assert_eq!(r.catno.as_deref(), Some("Antler 060"));
        assert_eq!(r.cover_url.as_deref(), Some("https://i.discogs.com/a.jpg"));
        assert_eq!(r.tracks.len(), 3, "headings are skipped");
        assert_eq!(r.tracks.iter().map(|t| t.number).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(r.tracks[0].duration_s, Some(340));
        assert_eq!(r.tracks[2].artist.as_deref(), Some("A Split-Second feat. Guest"));
        assert_eq!(genre_of(&r).as_deref(), Some("EBM"));
    }

    #[test]
    fn multi_disc_positions() {
        let v = json!({"id": 1, "title": "X", "tracklist": [
            {"position": "1-1", "title": "a"}, {"position": "1-2", "title": "b"},
            {"position": "CD2-1", "title": "c"}, {"position": "2.2", "title": "d"}]});
        let r = parse_release(&v).unwrap();
        assert_eq!(r.tracks.iter().map(|t| (t.disc, t.number)).collect::<Vec<_>>(), vec![(1, 1), (1, 2), (2, 1), (2, 2)]);
    }

    #[test]
    fn parses_search_hits() {
        let v = json!({"results": [
            {"id": 404108, "title": "A Split-Second - Flesh", "year": "1986", "country": "Belgium", "label": ["Antler (2)"],
             "catno": "Antler 060", "format": ["Vinyl", "12\""], "thumb": "https://i.discogs.com/t.jpg"},
            {"title": "no id"}]});
        let hits = parse_search(&v);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].label.as_deref(), Some("Antler"));
        assert_eq!(hits[0].format.as_deref(), Some("Vinyl, 12\""));
    }

    fn ft(disc: Option<u32>, number: Option<u32>, title: &str) -> FileTrack {
        FileTrack { disc, number, title: title.into() }
    }

    #[test]
    fn matches_files_to_release_tracks() {
        let r = parse_release(&release_json()).unwrap();
        // Same count: album order, whatever the titles.
        let files = vec![ft(None, Some(3), "x"), ft(None, Some(1), "y"), ft(None, Some(2), "z")];
        assert_eq!(match_tracks(&files, &r.tracks), vec![Some(2), Some(0), Some(1)]);
        // Fewer files: by title first, then by number.
        let files = vec![ft(None, Some(9), "Rigor Mortis"), ft(Some(1), Some(1), "Something else")];
        assert_eq!(match_tracks(&files, &r.tracks), vec![Some(2), Some(0)]);
        // No match at all.
        assert_eq!(match_tracks(&[ft(None, Some(7), "Nope")], &r.tracks), vec![None]);
    }

    #[test]
    fn proposes_only_real_changes() {
        let r = parse_release(&release_json()).unwrap();
        let cur = Current {
            title: "Flesh".into(),
            artist: "A Split - Second".into(),
            album_artist: "".into(),
            album: "Flesh".into(),
            genre: "Minimal".into(),
            year: "1986".into(),
            track_no: "1".into(),
            disc_no: "".into(),
            comment: "DJ; DJ-EBM; SW;".into(),
            label: "".into(),
            catalog_number: "Antler 060".into(),
            country: "".into(),
        };
        let ch = changes_for(&cur, &r, Some(&r.tracks[0]));
        let fields: Vec<&str> = ch.iter().map(|c| c.field).collect();
        assert_eq!(fields, vec!["artist", "albumArtist", "genre", "comment", "label", "country"]);
        let get = |f: &str| ch.iter().find(|c| c.field == f).unwrap();
        assert_eq!(get("genre").new, "EBM");
        assert_eq!(get("comment").new, "DJ; DJ-EBM; SW; New Beat; Industrial;");
        assert_eq!(get("label").new, "Antler");
    }
}
