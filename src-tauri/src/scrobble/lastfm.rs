//! Minimal Last.fm API client: signed POST requests, JSON responses.

use super::queue::{Sink, SubmitError};
use super::{Scrobble, TrackInfo};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const ENDPOINT: &str = "https://ws.audioscrobbler.com/2.0/";

#[derive(Debug, Clone, Deserialize)]
pub struct Credentials {
    pub api_key: String,
    pub api_secret: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub name: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// No connection, timeout, server error: try again later.
    Network(String),
    Api { code: i64, message: String },
}

impl ApiError {
    /// Worth retrying later (offline, service down, rate limit).
    pub fn is_temporary(&self) -> bool {
        match self {
            ApiError::Network(_) => true,
            ApiError::Api { code, .. } => matches!(code, 8 | 11 | 16 | 29),
        }
    }

    /// The session is no longer valid: the user has to sign in again.
    pub fn is_auth(&self) -> bool {
        matches!(self, ApiError::Api { code: 4 | 9 | 10 | 26, .. })
    }

    /// The user has not confirmed in the browser yet (during sign-in).
    pub fn is_unconfirmed_token(&self) -> bool {
        matches!(self, ApiError::Api { code: 14, .. })
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Network(e) => write!(f, "Keine Verbindung zu Last.fm ({e})"),
            ApiError::Api { code, message } => f.write_str(&crate::errors::err2("lastfm.api", code, message)),
        }
    }
}

/// Sends form parameters and returns the response body. Swappable for tests.
pub trait Transport: Send {
    fn post(&self, params: &[(String, String)]) -> Result<String, ApiError>;
}

pub struct HttpTransport {
    agent: ureq::Agent,
}

impl HttpTransport {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            // Last.fm reports API errors with HTTP 4xx and a JSON body; read the body ourselves.
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent }
    }
}

impl Transport for HttpTransport {
    fn post(&self, params: &[(String, String)]) -> Result<String, ApiError> {
        let mut resp = self
            .agent
            .post(ENDPOINT)
            .header("User-Agent", concat!("BeSide/", env!("CARGO_PKG_VERSION")))
            .send_form(params.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        let body = resp.body_mut().read_to_string().map_err(|e| ApiError::Network(e.to_string()))?;
        if status >= 500 && !body.contains("\"error\"") {
            return Err(ApiError::Network(format!("HTTP {status}")));
        }
        Ok(body)
    }
}

/// `api_sig`: all parameters except `format` sorted by name, concatenated as name+value,
/// followed by the secret, MD5 in hex.
pub fn signature(params: &[(String, String)], secret: &str) -> String {
    let mut sorted: Vec<&(String, String)> = params.iter().filter(|(k, _)| k != "format" && k != "callback").collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut s = String::new();
    for (k, v) in sorted {
        s.push_str(k);
        s.push_str(v);
    }
    s.push_str(secret);
    format!("{:x}", md5::compute(s.as_bytes()))
}

pub struct Api<T: Transport> {
    creds: Credentials,
    transport: T,
}

impl<T: Transport> Api<T> {
    pub fn new(creds: Credentials, transport: T) -> Self {
        Self { creds, transport }
    }

    pub fn auth_url(&self, token: &str) -> String {
        format!("https://www.last.fm/api/auth/?api_key={}&token={}", self.creds.api_key, token)
    }

    fn call(&self, method: &str, mut params: Vec<(String, String)>, session_key: Option<&str>) -> Result<Value, ApiError> {
        params.push(("method".into(), method.into()));
        params.push(("api_key".into(), self.creds.api_key.clone()));
        if let Some(sk) = session_key {
            params.push(("sk".into(), sk.into()));
        }
        let sig = signature(&params, &self.creds.api_secret);
        params.push(("api_sig".into(), sig));
        params.push(("format".into(), "json".into()));
        let body = self.transport.post(&params)?;
        let json: Value = serde_json::from_str(&body).map_err(|e| ApiError::Network(format!("unexpected response: {e}")))?;
        if let Some(code) = json.get("error").and_then(Value::as_i64) {
            let message = json.get("message").and_then(Value::as_str).unwrap_or("").to_string();
            return Err(ApiError::Api { code, message });
        }
        Ok(json)
    }

    pub fn get_token(&self) -> Result<String, ApiError> {
        let json = self.call("auth.getToken", Vec::new(), None)?;
        json.get("token").and_then(Value::as_str).map(str::to_string).ok_or_else(|| ApiError::Network("no token in response".into()))
    }

    pub fn get_session(&self, token: &str) -> Result<Session, ApiError> {
        let json = self.call("auth.getSession", vec![("token".into(), token.into())], None)?;
        let s = &json["session"];
        match (s["name"].as_str(), s["key"].as_str()) {
            (Some(name), Some(key)) => Ok(Session { name: name.into(), key: key.into() }),
            _ => Err(ApiError::Network("no session in response".into())),
        }
    }

    pub fn update_now_playing(&self, sk: &str, t: &TrackInfo) -> Result<(), ApiError> {
        let mut p = vec![("artist".into(), t.artist.clone()), ("track".into(), t.title.clone())];
        if !t.album.is_empty() {
            p.push(("album".into(), t.album.clone()));
        }
        if !t.album_artist.is_empty() && t.album_artist != t.artist {
            p.push(("albumArtist".into(), t.album_artist.clone()));
        }
        if t.duration_s > 0 {
            p.push(("duration".into(), t.duration_s.to_string()));
        }
        self.call("track.updateNowPlaying", p, Some(sk)).map(|_| ())
    }

    /// Sends up to 50 scrobbles in one request.
    pub fn scrobble(&self, sk: &str, batch: &[Scrobble]) -> Result<(), ApiError> {
        self.call("track.scrobble", scrobble_params(batch), Some(sk)).map(|_| ())
    }

    pub fn love(&self, sk: &str, artist: &str, title: &str, love: bool) -> Result<(), ApiError> {
        let method = if love { "track.love" } else { "track.unlove" };
        self.call(method, vec![("artist".into(), artist.into()), ("track".into(), title.into())], Some(sk)).map(|_| ())
    }
}

/// Last.fm as a target for the scrobble queue.
pub struct LastFmSink<'a, T: Transport> {
    pub api: &'a Api<T>,
    pub session_key: &'a str,
}

impl<T: Transport> Sink for LastFmSink<'_, T> {
    fn submit(&self, batch: &[Scrobble]) -> Result<(), SubmitError> {
        self.api.scrobble(self.session_key, batch).map_err(|e| {
            if e.is_auth() {
                SubmitError::SignedOut(e.to_string())
            } else if e.is_temporary() {
                SubmitError::Temporary(e.to_string())
            } else {
                SubmitError::Rejected(e.to_string())
            }
        })
    }
}

pub fn scrobble_params(batch: &[Scrobble]) -> Vec<(String, String)> {
    let mut p = Vec::new();
    for (i, s) in batch.iter().enumerate() {
        p.push((format!("artist[{i}]"), s.track.artist.clone()));
        p.push((format!("track[{i}]"), s.track.title.clone()));
        p.push((format!("timestamp[{i}]"), s.timestamp.to_string()));
        if !s.track.album.is_empty() {
            p.push((format!("album[{i}]"), s.track.album.clone()));
        }
        if !s.track.album_artist.is_empty() && s.track.album_artist != s.track.artist {
            p.push((format!("albumArtist[{i}]"), s.track.album_artist.clone()));
        }
        if s.track.duration_s > 0 {
            p.push((format!("duration[{i}]"), s.track.duration_s.to_string()));
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kv(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn signature_sorts_and_skips_format() {
        let p = kv(&[("token", "TOKEN"), ("method", "auth.getSession"), ("api_key", "KEY"), ("format", "json")]);
        assert_eq!(signature(&p, "SECRET"), "5479efdba54a79385144dca24a423b8a");
    }

    #[test]
    fn signature_uses_utf8_and_bracket_names() {
        let p = kv(&[("track[0]", "Jóga"), ("artist[0]", "Björk"), ("timestamp[0]", "100"), ("method", "track.scrobble"), ("sk", "SK"), ("api_key", "KEY")]);
        assert_eq!(signature(&p, "SECRET"), "0af04046d090e1d57c7c72861aa5bf5f");
    }

    #[test]
    fn scrobble_params_are_indexed() {
        let t = |artist: &str, album_artist: &str| TrackInfo { artist: artist.into(), title: "T".into(), album: "".into(), album_artist: album_artist.into(), duration_s: 0 };
        let p = scrobble_params(&[
            Scrobble { id: 1, track: t("A", "A"), timestamp: 10 },
            Scrobble { id: 2, track: t("B", "Various"), timestamp: 20 },
        ]);
        let keys: Vec<&str> = p.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["artist[0]", "track[0]", "timestamp[0]", "artist[1]", "track[1]", "timestamp[1]", "albumArtist[1]"]);
    }

    #[test]
    fn error_classes() {
        assert!(ApiError::Network("x".into()).is_temporary());
        assert!(ApiError::Api { code: 16, message: String::new() }.is_temporary());
        assert!(ApiError::Api { code: 9, message: String::new() }.is_auth());
        assert!(!ApiError::Api { code: 6, message: String::new() }.is_temporary());
        assert!(ApiError::Api { code: 14, message: String::new() }.is_unconfirmed_token());
    }
}
