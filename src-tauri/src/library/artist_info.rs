//! Information about artists: MusicBrainz (type, origin, dates, genres, members, links),
//! a Wikipedia summary found via Wikidata (in the UI language, falling back to English) and,
//! with a Discogs token, the Discogs profile and image. Cached in `artist_info` for 30 days.

use super::Library;
use crate::errors::{err, err0};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

const MB: &str = "https://musicbrainz.org/ws/2";
use crate::USER_AGENT;
const MAX_AGE_S: i64 = 30 * 86400;
/// MusicBrainz allows one request per second.
pub const MB_PAUSE: Duration = Duration::from_millis(1100);

// ---------- Data ----------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub name: String,
    pub begin: Option<String>,
    pub end: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    /// homepage, wikipedia, discogs, bandcamp, soundcloud, youtube, social, musicbrainz, other
    pub kind: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bio {
    pub text: String,
    pub url: String,
    /// "wikipedia" or "discogs"
    pub source: String,
    pub lang: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistInfo {
    pub mbid: Option<String>,
    /// MusicBrainz type: Person, Group, Orchestra, Choir, Character, Other
    pub kind: Option<String>,
    pub country: Option<String>,
    pub area: Option<String>,
    pub begin: Option<String>,
    pub end: Option<String>,
    pub disambiguation: Option<String>,
    pub genres: Vec<String>,
    pub members: Vec<Member>,
    pub links: Vec<Link>,
    pub bio: Option<Bio>,
    pub image: Option<String>,
    pub fetched_at: i64,
}

impl ArtistInfo {
    fn has_url(&self, url: &str) -> bool {
        self.links.iter().any(|l| l.url == url) || self.bio.as_ref().is_some_and(|b| b.url == url)
    }
}

// ---------- HTTP ----------

pub trait Http: Send + Sync {
    fn get(&self, url: &str, headers: &[(&str, String)]) -> Result<(u16, String), String>;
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
    fn get(&self, url: &str, headers: &[(&str, String)]) -> Result<(u16, String), String> {
        let mut req = self.0.get(url).header("Accept", "application/json");
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        let mut r = req.call().map_err(|e| err("artist.unreachable", e))?;
        let status = r.status().as_u16();
        Ok((status, r.body_mut().read_to_string().map_err(|e| e.to_string())?))
    }
}

fn json(http: &dyn Http, url: &str, headers: &[(&str, String)]) -> Result<Option<Value>, String> {
    let (status, body) = http.get(url, headers)?;
    match status {
        200 => serde_json::from_str(&body).map(Some).map_err(|e| e.to_string()),
        404 => Ok(None),
        503 | 429 => Err(err0("artist.rate_limited")),
        s => Err(err("artist.http_status", s)),
    }
}

/// Percent-encodes a query value or path segment.
fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ---------- Parsing (pure, tested) ----------

/// Best MusicBrainz search hit: same name (ignoring case and accents) with a high score.
pub fn pick_artist(search: &Value, name: &str) -> Option<String> {
    let want = super::search::fold(name);
    let hits = search.get("artists")?.as_array()?;
    let same = |h: &&Value| {
        let n = h.get("name").and_then(Value::as_str).map(super::search::fold);
        let alias = h.get("aliases").and_then(Value::as_array).is_some_and(|a| {
            a.iter().any(|x| x.get("name").and_then(Value::as_str).map(super::search::fold).as_deref() == Some(want.as_str()))
        });
        n.as_deref() == Some(want.as_str()) || alias
    };
    let score = |h: &Value| h.get("score").and_then(Value::as_i64).unwrap_or(0);
    hits.iter().filter(same).filter(|h| score(h) >= 90).max_by_key(|h| score(h))?.get("id")?.as_str().map(String::from)
}

fn link_kind(rel_type: &str, url: &str) -> &'static str {
    let host = url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or("").to_ascii_lowercase();
    let on = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    match rel_type {
        "official homepage" => "homepage",
        _ if on("instagram.com") => "instagram",
        _ if on("discogs.com") => "discogs",
        _ if on("last.fm") || on("lastfm.de") || on("lastfm.com") => "lastfm",
        _ if on("bandcamp.com") => "bandcamp",
        _ => "other",
    }
}

/// The links shown, in this order, at most one each; everything else on MusicBrainz is left out.
const SHOWN_LINKS: [&str; 5] = ["homepage", "instagram", "discogs", "lastfm", "bandcamp"];

/// Keeps the main links only. Also applied to cached entries, which may hold older, longer lists.
fn main_links(links: Vec<Link>) -> Vec<Link> {
    let mut out: Vec<Link> = Vec::new();
    for l in links {
        let kind = if l.kind == "homepage" { "homepage" } else { link_kind("", &l.url) };
        if SHOWN_LINKS.contains(&kind) && !out.iter().any(|o| o.kind == kind) {
            out.push(Link { kind: kind.to_string(), url: l.url });
        }
    }
    out.sort_by_key(|l| SHOWN_LINKS.iter().position(|k| *k == l.kind));
    out
}

/// Fills an ArtistInfo from a MusicBrainz artist lookup (inc=url-rels+artist-rels+genres).
/// Returns it together with the Wikidata ID, if linked.
pub fn parse_artist(v: &Value) -> (ArtistInfo, Option<String>) {
    let s = |val: &Value, k: &str| val.get(k).and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()).map(String::from);
    let life = v.get("life-span").cloned().unwrap_or(Value::Null);
    let mut genres: Vec<(i64, String)> = v
        .get("genres")
        .and_then(Value::as_array)
        .map(|g| g.iter().filter_map(|x| Some((x.get("count").and_then(Value::as_i64).unwrap_or(0), s(x, "name")?))).collect())
        .unwrap_or_default();
    genres.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

    let mut members = Vec::new();
    let mut links = Vec::new();
    let mut wikidata = None;
    for rel in v.get("relations").and_then(Value::as_array).into_iter().flatten() {
        let rtype = rel.get("type").and_then(Value::as_str).unwrap_or("");
        if rtype == "member of band" && rel.get("direction").and_then(Value::as_str) == Some("backward") {
            if let Some(name) = rel.get("artist").and_then(|a| s(a, "name")) {
                let m = Member { name, begin: s(rel, "begin"), end: s(rel, "end") };
                if !members.contains(&m) {
                    members.push(m);
                }
            }
        } else if let Some(url) = rel.get("url").and_then(|u| s(u, "resource")) {
            if rtype == "wikidata" {
                wikidata = url.rsplit('/').next().filter(|q| q.starts_with('Q')).map(String::from);
            } else if url.starts_with("https://") || url.starts_with("http://") {
                let kind = link_kind(rtype, &url).to_string();
                if !links.iter().any(|l: &Link| l.url == url) {
                    links.push(Link { kind, url });
                }
            }
        }
    }
    let links = main_links(links);
    let mbid = s(v, "id");
    let info = ArtistInfo {
        mbid,
        kind: s(v, "type"),
        country: s(v, "country"),
        area: v.get("area").and_then(|a| s(a, "name")),
        begin: s(&life, "begin"),
        end: s(&life, "end"),
        disambiguation: s(v, "disambiguation"),
        genres: genres.into_iter().take(6).map(|(_, n)| n).collect(),
        members,
        links,
        ..Default::default()
    };
    (info, wikidata)
}

/// Wikipedia article for the language, falling back to English: (lang, title).
pub fn pick_sitelink(wikidata: &Value, qid: &str, lang: &str) -> Option<(String, String)> {
    let links = wikidata.get("entities")?.get(qid)?.get("sitelinks")?;
    [lang, "en"].iter().find_map(|l| {
        let title = links.get(format!("{l}wiki"))?.get("title")?.as_str()?;
        Some((l.to_string(), title.to_string()))
    })
}

/// Discogs profile markup to plain text: "[a=Name]" → "Name", "[l=Label]" → "Label",
/// "[url=…]text[/url]" → "text", "[b]x[/b]" → "x", "[a123]" → "".
pub fn discogs_plain(markup: &str) -> String {
    let mut out = String::new();
    let mut rest = markup;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find(']') else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        };
        let tag = &rest[open + 1..open + close];
        if let Some(v) = tag.strip_prefix("a=").or_else(|| tag.strip_prefix("l=")).or_else(|| tag.strip_prefix("m=")) {
            out.push_str(&super::discogs::clean_name(v));
        }
        // [url=…], [b], [/b], [i], [a123] … produce no text of their own.
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out.replace("\r\n", "\n").trim().to_string()
}

// ---------- Fetching ----------

/// Time of the last MusicBrainz request, shared by all lookups (MusicBrainz allows one per second).
static MB_LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Waits until `pause` has passed since the previous MusicBrainz request of the whole app
/// (artist info, cover search: they share one limit of about one request per second).
pub fn mb_wait(pause: Duration) {
    let mut last = MB_LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(at) = *last {
        std::thread::sleep((at + pause).saturating_duration_since(std::time::Instant::now()));
    }
    *last = Some(std::time::Instant::now());
}
/// One artist lookup at a time; a second one for the same artist then finds it in the cache.
static FETCH_LOCK: std::sync::OnceLock<tauri::async_runtime::Mutex<()>> = std::sync::OnceLock::new();

/// MusicBrainz request: keeps the pause to the previous one and retries twice when busy.
fn mb_json(src: &Sources, url: &str) -> Result<Option<Value>, String> {
    let mut attempt = 0;
    loop {
        mb_wait(src.pause);
        match json(src.http, url, &[]) {
            Err(e) if e == err0("artist.rate_limited") && attempt < 2 => {
                attempt += 1;
                std::thread::sleep(src.pause * 2);
            }
            other => return other,
        }
    }
}

pub struct Sources<'a> {
    pub http: &'a dyn Http,
    pub discogs_token: Option<String>,
    pub pause: Duration,
}

/// Collects everything about an artist. `mbid` from the file tags, if known.
pub fn fetch(src: &Sources, name: &str, mbid: Option<String>, lang: &str) -> Result<ArtistInfo, String> {
    let mbid = match mbid {
        Some(id) => Some(id),
        None => {
            let q = format!("artist:\"{}\"", name.replace('"', ""));
            let search = mb_json(src, &format!("{MB}/artist?query={}&limit=8&fmt=json", enc(&q)))?;
            search.and_then(|s| pick_artist(&s, name))
        }
    };
    let Some(mbid) = mbid else {
        return Ok(ArtistInfo::default());
    };
    let Some(artist) = mb_json(src, &format!("{MB}/artist/{}?inc=url-rels+artist-rels+genres&fmt=json", enc(&mbid)))? else {
        return Ok(ArtistInfo::default());
    };
    let (mut info, qid) = parse_artist(&artist);

    // Wikipedia summary via Wikidata. Failures here only cost the biography.
    if let Some(qid) = qid {
        let wd = json(src.http, &format!("https://www.wikidata.org/wiki/Special:EntityData/{}.json", enc(&qid)), &[]).ok().flatten();
        if let Some((wlang, title)) = wd.as_ref().and_then(|w| pick_sitelink(w, &qid, lang)) {
            let url = format!("https://{wlang}.wikipedia.org/api/rest_v1/page/summary/{}", enc(&title.replace(' ', "_")));
            if let Ok(Some(sum)) = json(src.http, &url, &[]) {
                let text = sum.get("extract").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let page = sum.pointer("/content_urls/desktop/page").and_then(Value::as_str).unwrap_or("").to_string();
                if !text.is_empty() && page.starts_with("https://") {
                    info.bio = Some(Bio { text, url: page, source: "wikipedia".into(), lang: wlang });
                }
            }
        }
    }

    // Discogs (only through the MusicBrainz link, so it is the right artist).
    if let Some(token) = &src.discogs_token {
        let id = info.links.iter().find(|l| l.kind == "discogs").and_then(|l| l.url.trim_end_matches('/').rsplit('/').next().map(String::from));
        if let Some(id) = id.filter(|i| i.chars().all(|c| c.is_ascii_digit())) {
            let auth = [("Authorization", format!("Discogs token={token}"))];
            if let Ok(Some(d)) = json(src.http, &format!("https://api.discogs.com/artists/{id}"), &auth) {
                let images = d.get("images").and_then(Value::as_array);
                info.image = images
                    .and_then(|imgs| imgs.iter().find(|i| i.get("type").and_then(Value::as_str) == Some("primary")).or_else(|| imgs.first()))
                    .and_then(|i| i.get("uri").and_then(Value::as_str))
                    .filter(|u| u.starts_with("https://"))
                    .map(String::from);
                if info.bio.is_none() {
                    let text = discogs_plain(d.get("profile").and_then(Value::as_str).unwrap_or(""));
                    if !text.is_empty() {
                        info.bio = Some(Bio { text, url: format!("https://www.discogs.com/artist/{id}"), source: "discogs".into(), lang: "en".into() });
                    }
                }
            }
        }
    }
    info.mbid = Some(mbid);
    Ok(info)
}

// ---------- Cache ----------

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn name_key(name: &str) -> String {
    super::search::fold(name.trim())
}

pub fn cached(conn: &rusqlite::Connection, name: &str, lang: &str) -> Option<ArtistInfo> {
    conn.query_row("SELECT json FROM artist_info WHERE name_key = ?1 AND lang = ?2", [name_key(name), lang.to_string()], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|j| serde_json::from_str::<ArtistInfo>(&j).ok())
        .map(|mut info| {
            info.links = main_links(std::mem::take(&mut info.links));
            info
        })
}

pub fn store(conn: &rusqlite::Connection, name: &str, lang: &str, info: &ArtistInfo) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO artist_info (name_key, lang, json, fetched_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(name_key, lang) DO UPDATE SET json = excluded.json, fetched_at = excluded.fetched_at",
        rusqlite::params![name_key(name), lang, serde_json::to_string(info).unwrap_or_default(), info.fetched_at],
    )?;
    Ok(())
}

/// MusicBrainz artist ID from the tags of one of the artist's tracks (album artist = name).
fn mbid_from_files(lib: &Library, name: &str) -> Option<String> {
    use lofty::file::TaggedFileExt;
    use lofty::tag::ItemKey;
    let paths: Vec<String> = {
        let conn = lib.conn.lock().ok()?;
        let mut stmt = conn.prepare("SELECT path FROM tracks WHERE LOWER(TRIM(album_artist)) = LOWER(TRIM(?1)) LIMIT 3").ok()?;
        stmt.query_map([name], |r| r.get(0)).ok()?.filter_map(Result::ok).collect()
    };
    paths.iter().find_map(|p| {
        let file = lofty::read_from_path(p).ok()?;
        let tag = file.primary_tag().or_else(|| file.first_tag())?;
        let id = tag.get_string(ItemKey::MusicBrainzArtistId)?;
        // Several artists: "id1; id2" or "id1/id2" – only an unambiguous single ID is used.
        let id = id.trim();
        (id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then(|| id.to_string())
    })
}

#[tauri::command]
pub async fn artist_info(name: String, lang: String, refresh: bool, lib: State<'_, Library>) -> Result<ArtistInfo, String> {
    let lang = if lang == "de" { "de" } else { "en" }.to_string();
    let fresh_cached = || -> Result<Option<ArtistInfo>, String> {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        Ok(cached(&conn, &name, &lang).filter(|c| now() - c.fetched_at < MAX_AGE_S))
    };
    if !refresh && let Some(c) = fresh_cached()? {
        return Ok(c);
    }
    let _guard = FETCH_LOCK.get_or_init(|| tauri::async_runtime::Mutex::new(())).lock().await;
    // Someone else may have fetched it while we waited.
    if !refresh && let Some(c) = fresh_cached()? {
        return Ok(c);
    }
    let mbid = mbid_from_files(&lib, &name);
    let discogs_token = lib
        .setting("discogs.account")
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("token").and_then(Value::as_str).map(String::from));
    let (n, l) = (name.clone(), lang.clone());
    let mut info = tauri::async_runtime::spawn_blocking(move || {
        let http = UreqHttp::new();
        fetch(&Sources { http: &http, discogs_token, pause: MB_PAUSE }, &n, mbid, &l)
    })
    .await
    .map_err(|e| e.to_string())??;
    info.fetched_at = now();
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    store(&conn, &name, &lang, &info).map_err(|e| e.to_string())?;
    Ok(info)
}

/// Opens a link from an artist's cached information (and only such links) in the browser.
#[tauri::command]
pub fn artist_open_link(name: String, url: String, app: AppHandle, lib: State<'_, Library>) -> Result<(), String> {
    let known = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        ["de", "en"].iter().any(|l| cached(&conn, &name, l).is_some_and(|i| i.has_url(&url)))
    };
    if !known || !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(err0("scrobble.url_refused"));
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn picks_the_exact_artist() {
        let s = json!({"artists": [
            {"id": "x1", "name": "Front 242 Tribute", "score": 100},
            {"id": "x2", "name": "Front 242", "score": 98},
            {"id": "x3", "name": "front 242", "score": 60}
        ]});
        assert_eq!(pick_artist(&s, "Front 242").as_deref(), Some("x2"));
        let s = json!({"artists": [{"id": "y", "name": "Björk Guðmundsdóttir", "score": 95, "aliases": [{"name": "Björk"}]}]});
        assert_eq!(pick_artist(&s, "BJÖRK").as_deref(), Some("y"));
        assert_eq!(pick_artist(&json!({"artists": [{"id": "z", "name": "Other", "score": 100}]}), "Nope"), None);
    }

    fn artist_json() -> Value {
        json!({
            "id": "mb-1", "name": "Depeche Mode", "type": "Group", "country": "GB",
            "area": {"name": "United Kingdom"}, "life-span": {"begin": "1980", "end": null},
            "genres": [{"name": "synth-pop", "count": 12}, {"name": "new wave", "count": 5}, {"name": "electronic", "count": 12}],
            "relations": [
                {"type": "member of band", "direction": "backward", "artist": {"name": "Dave Gahan"}, "begin": "1980"},
                {"type": "member of band", "direction": "backward", "artist": {"name": "Vince Clarke"}, "begin": "1980", "end": "1981"},
                {"type": "member of band", "direction": "forward", "artist": {"name": "Some Band"}},
                {"type": "wikidata", "url": {"resource": "https://www.wikidata.org/wiki/Q484050"}},
                {"type": "discogs", "url": {"resource": "https://www.discogs.com/artist/2725"}},
                {"type": "official homepage", "url": {"resource": "https://www.depechemode.com/"}},
                {"type": "free streaming", "url": {"resource": "javascript:alert(1)"}}
            ]
        })
    }

    #[test]
    fn parses_musicbrainz_artist() {
        let (info, qid) = parse_artist(&artist_json());
        assert_eq!(qid.as_deref(), Some("Q484050"));
        assert_eq!((info.kind.as_deref(), info.country.as_deref(), info.begin.as_deref()), (Some("Group"), Some("GB"), Some("1980")));
        assert_eq!(info.genres, vec!["electronic", "synth-pop", "new wave"]);
        assert_eq!(info.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), vec!["Dave Gahan", "Vince Clarke"]);
        assert_eq!(info.members[1].end.as_deref(), Some("1981"));
        let kinds: Vec<&str> = info.links.iter().map(|l| l.kind.as_str()).collect();
        assert_eq!(kinds, vec!["homepage", "discogs"], "non-http links are dropped");
    }

    #[test]
    fn keeps_only_the_main_links() {
        let l = |kind: &str, url: &str| Link { kind: kind.into(), url: url.into() };
        let links = main_links(vec![
            l("other", "https://www.youtube.com/tool"),
            l("other", "https://bandcamp.com/x"),
            l("other", "https://www.last.fm/music/Tool"),
            l("social", "https://www.instagram.com/toolmusic/"),
            l("social", "https://www.instagram.com/second/"),
            l("discogs", "https://www.discogs.com/artist/37158"),
            l("homepage", "https://toolband.com/"),
            l("other", "https://twitter.com/toolmusic"),
            l("musicbrainz", "https://musicbrainz.org/artist/x"),
        ]);
        let got: Vec<(&str, &str)> = links.iter().map(|l| (l.kind.as_str(), l.url.as_str())).collect();
        assert_eq!(
            got,
            vec![
                ("homepage", "https://toolband.com/"),
                ("instagram", "https://www.instagram.com/toolmusic/"),
                ("discogs", "https://www.discogs.com/artist/37158"),
                ("lastfm", "https://www.last.fm/music/Tool"),
                ("bandcamp", "https://bandcamp.com/x"),
            ]
        );
    }

    #[test]
    fn picks_wikipedia_language_with_fallback() {
        let w = json!({"entities": {"Q1": {"sitelinks": {"enwiki": {"title": "Depeche Mode"}, "frwiki": {"title": "Depeche Mode (fr)"}}}}});
        assert_eq!(pick_sitelink(&w, "Q1", "de"), Some(("en".into(), "Depeche Mode".into())));
        let w = json!({"entities": {"Q1": {"sitelinks": {"dewiki": {"title": "Depeche Mode"}, "enwiki": {"title": "x"}}}}});
        assert_eq!(pick_sitelink(&w, "Q1", "de"), Some(("de".into(), "Depeche Mode".into())));
    }

    #[test]
    fn strips_discogs_markup() {
        assert_eq!(
            discogs_plain("Founded by [a=Vince Clarke (2)] on [l=Mute]. See [url=https://x.y]the site[/url] and [b]more[/b] [a12345]."),
            "Founded by Vince Clarke on Mute. See the site and more ."
        );
    }

    struct Fake(HashMap<&'static str, (u16, String)>);

    impl Http for Fake {
        fn get(&self, url: &str, _: &[(&str, String)]) -> Result<(u16, String), String> {
            self.0.iter().find(|(k, _)| url.starts_with(*k)).map(|(_, v)| v.clone()).ok_or_else(|| format!("unexpected {url}"))
        }
    }

    #[test]
    fn fetches_all_sources() {
        let mut m = HashMap::new();
        m.insert("https://musicbrainz.org/ws/2/artist?", (200, json!({"artists": [{"id": "mb-1", "name": "Depeche Mode", "score": 100}]}).to_string()));
        m.insert("https://musicbrainz.org/ws/2/artist/mb-1", (200, artist_json().to_string()));
        m.insert("https://www.wikidata.org/", (200, json!({"entities": {"Q484050": {"sitelinks": {"dewiki": {"title": "Depeche Mode"}}}}}).to_string()));
        m.insert(
            "https://de.wikipedia.org/api/rest_v1/page/summary/Depeche_Mode",
            (200, json!({"extract": "Depeche Mode ist eine Band.", "content_urls": {"desktop": {"page": "https://de.wikipedia.org/wiki/Depeche_Mode"}}}).to_string()),
        );
        m.insert("https://api.discogs.com/artists/2725", (200, json!({"profile": "x", "images": [{"type": "primary", "uri": "https://i.discogs.com/dm.jpg"}]}).to_string()));
        let http = Fake(m);
        let info = fetch(&Sources { http: &http, discogs_token: Some("t".into()), pause: Duration::ZERO }, "Depeche Mode", None, "de").unwrap();
        assert_eq!(info.mbid.as_deref(), Some("mb-1"));
        let bio = info.bio.unwrap();
        assert_eq!((bio.source.as_str(), bio.lang.as_str()), ("wikipedia", "de"));
        assert_eq!(info.image.as_deref(), Some("https://i.discogs.com/dm.jpg"));
    }

    struct Busy(std::sync::atomic::AtomicUsize);

    impl Http for Busy {
        fn get(&self, _: &str, _: &[(&str, String)]) -> Result<(u16, String), String> {
            let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(if n < 2 { (503, String::new()) } else { (200, json!({"artists": []}).to_string()) })
        }
    }

    #[test]
    fn retries_when_musicbrainz_is_busy() {
        let busy = Busy(Default::default());
        let src = Sources { http: &busy, discogs_token: None, pause: Duration::ZERO };
        assert_eq!(fetch(&src, "Nobody", None, "en").unwrap(), ArtistInfo::default());
        assert_eq!(busy.0.load(std::sync::atomic::Ordering::SeqCst), 3, "two retries, then success");
        // Busy every time: the error comes through after the retries.
        struct AlwaysBusy;
        impl Http for AlwaysBusy {
            fn get(&self, _: &str, _: &[(&str, String)]) -> Result<(u16, String), String> {
                Ok((503, String::new()))
            }
        }
        let src = Sources { http: &AlwaysBusy, discogs_token: None, pause: Duration::ZERO };
        assert_eq!(fetch(&src, "Nobody", None, "en").unwrap_err(), err0("artist.rate_limited"));
    }

    #[test]
    fn unknown_artist_gives_empty_info() {
        let mut m = HashMap::new();
        m.insert("https://musicbrainz.org/ws/2/artist?", (200, json!({"artists": []}).to_string()));
        let info = fetch(&Sources { http: &Fake(m), discogs_token: None, pause: Duration::ZERO }, "Nobody", None, "en").unwrap();
        assert_eq!(info, ArtistInfo::default());
    }

    /// Real requests: `cargo test -- --ignored artist_info_live --nocapture`
    #[test]
    #[ignore]
    fn artist_info_live() {
        let http = UreqHttp::new();
        let info = fetch(&Sources { http: &http, discogs_token: None, pause: MB_PAUSE }, "Depeche Mode", None, "de").unwrap();
        println!("{info:#?}");
        assert!(info.mbid.is_some() && info.bio.is_some());
    }

    #[test]
    fn cache_roundtrip_ignores_case() {
        let conn = crate::db::open_in_memory().unwrap();
        let info = ArtistInfo { kind: Some("Person".into()), fetched_at: 5, ..Default::default() };
        store(&conn, "Björk", "de", &info).unwrap();
        assert_eq!(cached(&conn, "BJÖRK ", "de"), Some(info));
        assert_eq!(cached(&conn, "björk", "en"), None);
    }
}
