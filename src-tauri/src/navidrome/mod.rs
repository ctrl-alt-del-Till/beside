//! Navidrome as a second source, over the Subsonic API: play only (no ratings or play counts go
//! back). Songs without a local twin become rows in `tracks` with a `navidrome:` path; songs that
//! also exist locally are played locally, with the Navidrome copy as a fallback (`remote_id`).

pub mod commands;
pub mod stream;
pub mod sync;

use serde_json::Value;
use std::sync::RwLock;
use std::time::Duration;

pub const SETTING_URL: &str = "navidrome.url";
pub const SETTING_USER: &str = "navidrome.user";
pub const SETTING_TOKEN: &str = "navidrome.token";
pub const SETTING_SALT: &str = "navidrome.salt";

/// Path prefix of Navidrome songs: `navidrome:<album id>/<song id>.<suffix>`.
pub const PREFIX: &str = "navidrome:";
const API_VERSION: &str = "1.16.1";
const CLIENT: &str = "BeSide";

/// Server and credentials. The password itself is never stored, only the salted token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub url: String,
    pub user: String,
    pub token: String,
    pub salt: String,
}

static CONFIG: RwLock<Option<Config>> = RwLock::new(None);

/// The connected server, if any.
pub fn current() -> Option<Config> {
    CONFIG.read().ok()?.clone()
}

pub fn set_current(config: Option<Config>) {
    if let Ok(mut c) = CONFIG.write() {
        *c = config;
    }
}

pub fn is_remote(path: &str) -> bool {
    path.starts_with(PREFIX)
}

/// The library path of a Navidrome song. The album id as "folder" keeps a Navidrome album
/// together (see `compilations`), the suffix tells the decoders the format.
pub fn song_path(album_id: &str, song_id: &str, suffix: &str) -> String {
    format!("{PREFIX}{album_id}/{song_id}.{}", suffix.to_ascii_lowercase())
}

/// The song id of a `navidrome:` path.
pub fn song_id(path: &str) -> Option<&str> {
    let rest = path.strip_prefix(PREFIX)?;
    let file = rest.rsplit('/').next()?;
    Some(file.rsplit_once('.').map_or(file, |(id, _)| id))
}

/// Subsonic token: md5(password + salt).
pub fn token(password: &str, salt: &str) -> String {
    format!("{:x}", md5::compute(format!("{password}{salt}")))
}

/// A salt that differs every time (it only has to be unpredictable enough to not repeat).
pub fn new_salt() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{:x}", md5::compute(format!("{nanos}-{}", std::process::id())))[..12].to_string()
}

/// Server address as typed: "nas:4533" becomes "http://nas:4533", a trailing slash goes.
pub fn normalize_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    if url.contains("://") { url.to_string() } else { format!("http://{url}") }
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Config {
    /// Full URL of an API method with authentication and `extra` parameters.
    pub fn url_for(&self, method: &str, extra: &[(&str, &str)]) -> String {
        let mut q = format!(
            "u={}&t={}&s={}&v={API_VERSION}&c={CLIENT}&f=json",
            encode(&self.user),
            encode(&self.token),
            encode(&self.salt)
        );
        for (k, v) in extra {
            q.push_str(&format!("&{k}={}", encode(v)));
        }
        format!("{}/rest/{method}?{q}", self.url)
    }

    /// The original file, untouched (no transcoding).
    pub fn stream_url(&self, song_id: &str) -> String {
        self.url_for("stream", &[("id", song_id), ("format", "raw")])
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent(crate::USER_AGENT)
        .build()
        .into()
}

/// Calls an API method and returns its `subsonic-response`, or a coded error.
pub fn call(config: &Config, method: &str, extra: &[(&str, &str)]) -> Result<Value, String> {
    let mut r = agent().get(config.url_for(method, extra)).call().map_err(|e| crate::errors::err("navidrome.unreachable", e))?;
    let status = r.status().as_u16();
    let body = r.body_mut().read_to_string().map_err(|e| crate::errors::err("navidrome.unreachable", e))?;
    let json: Value = serde_json::from_str(&body).map_err(|_| crate::errors::err("navidrome.not_subsonic", status))?;
    let resp = json.get("subsonic-response").cloned().ok_or_else(|| crate::errors::err("navidrome.not_subsonic", status))?;
    if resp.get("status").and_then(Value::as_str) == Some("ok") {
        return Ok(resp);
    }
    let code = resp.pointer("/error/code").and_then(Value::as_i64).unwrap_or(0);
    let message = resp.pointer("/error/message").and_then(Value::as_str).unwrap_or("").to_string();
    // 40: wrong user name or password, 41: token authentication not supported (LDAP).
    Err(match code {
        40 | 41 => crate::errors::err0("navidrome.auth"),
        _ => crate::errors::err("navidrome.failed", message),
    })
}

/// Raw bytes of a cover image.
pub fn cover(config: &Config, cover_id: &str) -> Result<Vec<u8>, String> {
    let mut r = agent().get(config.url_for("getCoverArt", &[("id", cover_id), ("size", "1000")])).call().map_err(|e| e.to_string())?;
    if r.status().as_u16() != 200 {
        return Err(format!("status {}", r.status().as_u16()));
    }
    r.body_mut().with_config().limit(30 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        let p = song_path("al1", "so2", "FLAC");
        assert_eq!(p, "navidrome:al1/so2.flac");
        assert!(is_remote(&p));
        assert_eq!(song_id(&p), Some("so2"));
        assert_eq!(song_id("navidrome:al1/so2"), Some("so2"));
        assert_eq!(song_id("C:/Musik/a.flac"), None);
    }

    #[test]
    fn token_and_url() {
        // Example from the Subsonic API documentation.
        assert_eq!(token("sesame", "c19b2d"), "26719a1196d2a940705a59634eb18eab");
        assert_eq!(normalize_url(" nas:4533/ "), "http://nas:4533");
        assert_eq!(normalize_url("https://music.example.org/"), "https://music.example.org");
        let c = Config { url: "http://nas:4533".into(), user: "a b".into(), token: "t".into(), salt: "s".into() };
        assert_eq!(c.stream_url("x"), "http://nas:4533/rest/stream?u=a%20b&t=t&s=s&v=1.16.1&c=BeSide&f=json&id=x&format=raw");
    }
}
