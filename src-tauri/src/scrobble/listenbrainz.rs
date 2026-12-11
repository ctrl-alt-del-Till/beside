//! ListenBrainz client: token sign-in, "playing now" and listen submission (free, open API).

use super::queue::{Sink, SubmitError};
use super::{Scrobble, TrackInfo};
use serde_json::{Value, json};
use std::time::Duration;

const API: &str = "https://api.listenbrainz.org/1";
const CLIENT: &str = "BeSide";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// One HTTP exchange; swappable for tests. Returns (status, body).
pub trait Http: Send {
    fn get(&self, path: &str, token: &str) -> Result<(u16, String), String>;
    fn post(&self, path: &str, token: &str, body: &str) -> Result<(u16, String), String>;
}

pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .user_agent(crate::USER_AGENT)
            .build()
            .into();
        Self { agent }
    }
}

impl Http for UreqHttp {
    fn get(&self, path: &str, token: &str) -> Result<(u16, String), String> {
        let mut r = self
            .agent
            .get(format!("{API}{path}"))
            .header("Authorization", format!("Token {token}"))
            .call()
            .map_err(|e| e.to_string())?;
        let status = r.status().as_u16();
        Ok((status, r.body_mut().read_to_string().map_err(|e| e.to_string())?))
    }

    fn post(&self, path: &str, token: &str, body: &str) -> Result<(u16, String), String> {
        let mut r = self
            .agent
            .post(format!("{API}{path}"))
            .header("Authorization", format!("Token {token}"))
            .header("Content-Type", "application/json")
            .send(body)
            .map_err(|e| e.to_string())?;
        let status = r.status().as_u16();
        Ok((status, r.body_mut().read_to_string().map_err(|e| e.to_string())?))
    }
}

fn metadata(t: &TrackInfo) -> Value {
    let mut info = json!({
        "media_player": CLIENT,
        "submission_client": CLIENT,
        "submission_client_version": VERSION,
    });
    if t.duration_s > 0 {
        info["duration_ms"] = json!(t.duration_s * 1000);
    }
    let mut meta = json!({ "artist_name": t.artist, "track_name": t.title, "additional_info": info });
    if !t.album.is_empty() {
        meta["release_name"] = json!(t.album);
    }
    meta
}

/// Request body for `submit-listens`. One listen is "single", several are "import".
pub fn listens_body(batch: &[Scrobble]) -> String {
    let payload: Vec<Value> = batch.iter().map(|s| json!({ "listened_at": s.timestamp, "track_metadata": metadata(&s.track) })).collect();
    let kind = if batch.len() == 1 { "single" } else { "import" };
    json!({ "listen_type": kind, "payload": payload }).to_string()
}

pub fn playing_now_body(t: &TrackInfo) -> String {
    json!({ "listen_type": "playing_now", "payload": [{ "track_metadata": metadata(t) }] }).to_string()
}

/// Maps a response to the queue's error classes.
pub fn classify(result: Result<(u16, String), String>) -> Result<String, SubmitError> {
    let (status, body) = result.map_err(SubmitError::Temporary)?;
    let message = || {
        serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| format!("HTTP {status}"))
    };
    match status {
        200..=299 => Ok(body),
        401 | 403 => Err(SubmitError::SignedOut(format!("ListenBrainz: {}", message()))),
        429 | 500..=599 => Err(SubmitError::Temporary(format!("ListenBrainz: {}", message()))),
        _ => Err(SubmitError::Rejected(format!("ListenBrainz: {}", message()))),
    }
}

pub struct ListenBrainz<H: Http> {
    pub token: String,
    pub http: H,
}

impl<H: Http> ListenBrainz<H> {
    /// Checks the token and returns the user name.
    pub fn validate(&self) -> Result<String, String> {
        let body = classify(self.http.get("/validate-token", &self.token)).map_err(|e| e.message())?;
        let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        match (v["valid"].as_bool(), v["user_name"].as_str()) {
            (Some(true), Some(name)) => Ok(name.to_string()),
            _ => Err(crate::errors::err0("listenbrainz.invalid_token")),
        }
    }

    pub fn playing_now(&self, t: &TrackInfo) -> Result<(), SubmitError> {
        classify(self.http.post("/submit-listens", &self.token, &playing_now_body(t))).map(|_| ())
    }
}

impl<H: Http> Sink for ListenBrainz<H> {
    fn submit(&self, batch: &[Scrobble]) -> Result<(), SubmitError> {
        classify(self.http.post("/submit-listens", &self.token, &listens_body(batch))).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> TrackInfo {
        TrackInfo { artist: "Björk".into(), title: "Jóga".into(), album: "Homogenic".into(), album_artist: "Björk".into(), duration_s: 305 }
    }

    #[test]
    fn single_and_import_bodies() {
        let one: Value = serde_json::from_str(&listens_body(&[Scrobble { id: 1, track: track(), timestamp: 1700 }])).unwrap();
        assert_eq!(one["listen_type"], "single");
        assert_eq!(one["payload"][0]["listened_at"], 1700);
        assert_eq!(one["payload"][0]["track_metadata"]["artist_name"], "Björk");
        assert_eq!(one["payload"][0]["track_metadata"]["release_name"], "Homogenic");
        assert_eq!(one["payload"][0]["track_metadata"]["additional_info"]["duration_ms"], 305_000);
        let two: Value = serde_json::from_str(&listens_body(&[
            Scrobble { id: 1, track: track(), timestamp: 1 },
            Scrobble { id: 2, track: track(), timestamp: 2 },
        ]))
        .unwrap();
        assert_eq!(two["listen_type"], "import");
        assert_eq!(two["payload"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn playing_now_has_no_timestamp() {
        let v: Value = serde_json::from_str(&playing_now_body(&track())).unwrap();
        assert_eq!(v["listen_type"], "playing_now");
        assert!(v["payload"][0].get("listened_at").is_none());
    }

    #[test]
    fn status_classes() {
        assert!(classify(Ok((200, "{}".into()))).is_ok());
        assert!(matches!(classify(Ok((401, r#"{"error":"Invalid authorization token."}"#.into()))), Err(SubmitError::SignedOut(m)) if m.contains("Invalid")));
        assert!(matches!(classify(Ok((429, String::new()))), Err(SubmitError::Temporary(_))));
        assert!(matches!(classify(Ok((503, String::new()))), Err(SubmitError::Temporary(_))));
        assert!(matches!(classify(Ok((400, String::new()))), Err(SubmitError::Rejected(_))));
        assert!(matches!(classify(Err("offline".into())), Err(SubmitError::Temporary(_))));
    }

    struct Fake(u16, &'static str);
    impl Http for Fake {
        fn get(&self, _: &str, _: &str) -> Result<(u16, String), String> {
            Ok((self.0, self.1.into()))
        }
        fn post(&self, _: &str, _: &str, _: &str) -> Result<(u16, String), String> {
            Ok((self.0, self.1.into()))
        }
    }

    #[test]
    fn token_validation() {
        let ok = ListenBrainz { token: "t".into(), http: Fake(200, r#"{"code":200,"valid":true,"user_name":"till"}"#) };
        assert_eq!(ok.validate().unwrap(), "till");
        let bad = ListenBrainz { token: "t".into(), http: Fake(200, r#"{"code":200,"valid":false}"#) };
        assert!(bad.validate().is_err());
    }
}
