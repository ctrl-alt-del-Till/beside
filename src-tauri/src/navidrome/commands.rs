//! Tauri commands: connect, sync, disconnect, status.

use super::{Config, SETTING_SALT, SETTING_TOKEN, SETTING_URL, SETTING_USER, call, current, set_current};
use crate::library::Library;
use crate::library::scanner::ScanSummary;
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, State};

pub const EVENT_SYNC_FINISHED: &str = "navidrome://sync-finished";

/// Time and error of the last sync (this session).
static LAST: Mutex<(Option<i64>, Option<String>)> = Mutex::new((None, None));

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NavidromeStatus {
    pub url: Option<String>,
    pub user: Option<String>,
    /// Songs only on the server (rows of their own).
    pub tracks: i64,
    /// Local tracks with a copy on the server.
    pub linked: i64,
    pub last_sync: Option<i64>,
    pub error: Option<String>,
}

/// Loads the stored connection (app start).
pub fn load(lib: &Library) {
    let get = |k: &str| lib.setting(k).filter(|v| !v.is_empty());
    let config = match (get(SETTING_URL), get(SETTING_USER), get(SETTING_TOKEN), get(SETTING_SALT)) {
        (Some(url), Some(user), Some(token), Some(salt)) => Some(Config { url, user, token, salt }),
        _ => None,
    };
    set_current(config);
}

/// Called by the scan thread after a sync.
pub fn finished(app: &AppHandle, result: &Result<ScanSummary, String>) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    if let Ok(mut last) = LAST.lock() {
        *last = match result {
            Ok(_) => (Some(now), None),
            Err(e) if e == "cancelled" => last.clone(),
            Err(e) => (last.0, Some(e.clone())),
        };
    }
    let _ = app.emit(EVENT_SYNC_FINISHED, result);
}

fn status(lib: &Library) -> Result<NavidromeStatus, String> {
    let config = current();
    let (tracks, linked) = lib.with_conn(|c| {
        c.query_row(
            "SELECT COUNT(*) FILTER (WHERE path LIKE 'navidrome:%'), COUNT(*) FILTER (WHERE remote_id IS NOT NULL) FROM tracks",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    })?;
    let (last_sync, error) = LAST.lock().map(|l| l.clone()).unwrap_or_default();
    Ok(NavidromeStatus { url: config.as_ref().map(|c| c.url.clone()), user: config.map(|c| c.user), tracks, linked, last_sync, error })
}

#[tauri::command]
pub fn navidrome_status(lib: State<'_, Library>) -> Result<NavidromeStatus, String> {
    status(&lib)
}

/// Checks the credentials with `ping`, stores them (as salted token) and starts a sync.
#[tauri::command]
pub async fn navidrome_connect(url: String, user: String, password: String, lib: State<'_, Library>, app: AppHandle) -> Result<NavidromeStatus, String> {
    let salt = super::new_salt();
    let config = Config { url: super::normalize_url(&url), user: user.trim().to_string(), token: super::token(&password, &salt), salt };
    let probe = config.clone();
    tauri::async_runtime::spawn_blocking(move || call(&probe, "ping", &[])).await.map_err(|e| e.to_string())??;
    for (key, value) in [(SETTING_URL, &config.url), (SETTING_USER, &config.user), (SETTING_TOKEN, &config.token), (SETTING_SALT, &config.salt)] {
        lib.set_setting(key, value)?;
    }
    set_current(Some(config));
    if let Ok(mut last) = LAST.lock() {
        *last = (None, None);
    }
    lib.request_remote_sync(app);
    status(&lib)
}

#[tauri::command]
pub fn navidrome_sync(lib: State<'_, Library>, app: AppHandle) -> Result<(), String> {
    if current().is_none() {
        return Err(crate::errors::err0("navidrome.not_connected"));
    }
    lib.request_remote_sync(app);
    Ok(())
}

/// Forgets the server and removes its songs from the library (local tracks stay).
#[tauri::command]
pub fn navidrome_disconnect(lib: State<'_, Library>) -> Result<NavidromeStatus, String> {
    set_current(None);
    for key in [SETTING_URL, SETTING_USER, SETTING_TOKEN, SETTING_SALT] {
        lib.set_setting(key, "")?;
    }
    lib.with_conn(super::sync::remove_all)?;
    if let Ok(mut last) = LAST.lock() {
        *last = (None, None);
    }
    status(&lib)
}
