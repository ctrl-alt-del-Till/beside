//! In-app updates with two channels. Stable asks GitHub's newest published release for
//! `latest.json`; beta asks `beta.json` on the fixed release `update-channel`, which the release
//! workflow points at the newer of the last beta and the last stable version (so beta users get
//! stable fixes too). Only newer versions are offered: switching beta off keeps the beta until a
//! stable version overtakes it (an older version could not read the upgraded database).
//!
//! Done in Rust because the JS `check()` cannot choose the address.

use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::{AppHandle, State, Url};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

const STABLE: &str = "https://github.com/ctrl-alt-del-Till/beside/releases/latest/download/latest.json";
const BETA: &str = "https://github.com/ctrl-alt-del-Till/beside/releases/download/update-channel/beta.json";

/// The update found by the last check, kept for the install.
#[derive(Default)]
pub struct PendingUpdate(Mutex<Option<Update>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
}

#[derive(Serialize, Clone)]
pub struct Progress {
    pub done: u64,
    pub total: Option<u64>,
}

/// `None` when this is the newest version, or when the channel has no release yet.
/// Errors: "offline" when GitHub cannot be reached, otherwise the plugin's message.
#[tauri::command]
pub async fn update_check(beta: bool, app: AppHandle, pending: State<'_, PendingUpdate>) -> Result<Option<UpdateInfo>, String> {
    let url = Url::parse(if beta { BETA } else { STABLE }).map_err(|e| e.to_string())?;
    let updater = app
        .updater_builder()
        .endpoints(vec![url])
        .map_err(|e| e.to_string())?
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let found = match updater.check().await {
        Ok(found) => found,
        // No published release (with a `latest.json` / `beta.json`) yet.
        Err(Error::ReleaseNotFound) => None,
        Err(Error::Reqwest(_) | Error::Network(_)) => return Err("offline".into()),
        Err(e) => return Err(e.to_string()),
    };
    let info = found.as_ref().map(|u| UpdateInfo { version: u.version.clone(), current_version: u.current_version.clone() });
    *pending.0.lock().map_err(|e| e.to_string())? = found;
    Ok(info)
}

/// Downloads and installs the update from the last check. The frontend restarts the app afterwards.
#[tauri::command]
pub async fn update_install(on_progress: Channel<Progress>, pending: State<'_, PendingUpdate>) -> Result<(), String> {
    let update = pending.0.lock().map_err(|e| e.to_string())?.clone().ok_or("no update found")?;
    let mut done = 0u64;
    update
        .download_and_install(
            |chunk, total| {
                done += chunk as u64;
                let _ = on_progress.send(Progress { done, total });
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())
}
