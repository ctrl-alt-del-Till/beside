//! Scrobbling to ListenBrainz and Last.fm: "now playing", plays with an offline queue per
//! service, optional Last.fm love sync.
//!
//! - ListenBrainz: free; the user pastes the personal token from listenbrainz.org/settings.
//! - Last.fm: since 12/2026 an API key needs a Pro subscription. Key and secret come from
//!   `lastfm.json` in the app config folder (never in the repo): `{ "api_key": "…", "api_secret": "…" }`.
//!   Without that file Last.fm simply stays off.

pub mod lastfm;
pub mod listenbrainz;
pub mod queue;

use crate::db;
use lastfm::{Api, Credentials, HttpTransport, LastFmSink, Session};
use listenbrainz::{ListenBrainz, UreqHttp};
use queue::{FlushOutcome, Service};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

/// What the services need to know about a track.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackInfo {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub album_artist: String,
    pub duration_s: u64,
}

/// A play waiting in the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Scrobble {
    pub id: i64,
    pub track: TrackInfo,
    /// Unix time the track started playing.
    pub timestamp: i64,
}

const SETTING_LFM_SESSION: &str = "lastfm.session";
const SETTING_LFM_SCROBBLE: &str = "lastfm.scrobble";
const SETTING_LFM_LOVE: &str = "lastfm.love_sync";
const SETTING_LB_ACCOUNT: &str = "listenbrainz.account";
const SETTING_LB_SCROBBLE: &str = "listenbrainz.scrobble";
/// Even when all is well, look at the queues now and then.
const IDLE_CHECK: Duration = Duration::from_secs(300);
const RETRY_MIN: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(30 * 60);

enum Msg {
    NowPlaying(TrackInfo),
    Scrobble(TrackInfo, i64),
    Love(TrackInfo, bool),
    Flush,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LbAccount {
    user: String,
    token: String,
}

#[derive(Default)]
struct Shared {
    lfm_creds: Option<Credentials>,
    lfm_session: Option<Session>,
    lfm_scrobble: bool,
    lfm_love: bool,
    lfm_error: Option<String>,
    lb_account: Option<LbAccount>,
    lb_scrobble: bool,
    lb_error: Option<String>,
}

pub struct Scrobbler {
    tx: Mutex<Sender<Msg>>,
    shared: Arc<Mutex<Shared>>,
    db_path: PathBuf,
    lfm_config_path: PathBuf,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastFmStatus {
    pub configured: bool,
    pub config_path: String,
    pub user: Option<String>,
    pub pending: usize,
    pub scrobbling: bool,
    pub love_sync: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenBrainzStatus {
    pub user: Option<String>,
    pub pending: usize,
    pub scrobbling: bool,
    pub last_error: Option<String>,
}

fn setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional().ok().flatten()
}

fn set_setting(conn: &Connection, key: &str, value: Option<&str>) -> rusqlite::Result<()> {
    match value {
        Some(v) => conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, v],
        )?,
        None => conn.execute("DELETE FROM settings WHERE key = ?1", [key])?,
    };
    Ok(())
}

fn load_credentials(path: &Path) -> Option<Credentials> {
    let text = std::fs::read_to_string(path).ok()?;
    let c: Credentials = serde_json::from_str(&text).ok()?;
    (!c.api_key.trim().is_empty() && !c.api_secret.trim().is_empty())
        .then(|| Credentials { api_key: c.api_key.trim().into(), api_secret: c.api_secret.trim().into() })
}

impl Scrobbler {
    pub fn start(db_path: PathBuf, lfm_config_path: PathBuf) -> Result<Self, String> {
        let conn = db::open(&db_path).map_err(|e| e.to_string())?;
        let shared = Arc::new(Mutex::new(Shared {
            lfm_creds: load_credentials(&lfm_config_path),
            lfm_session: setting(&conn, SETTING_LFM_SESSION).and_then(|s| serde_json::from_str(&s).ok()),
            lfm_scrobble: setting(&conn, SETTING_LFM_SCROBBLE).as_deref() != Some("0"),
            lfm_love: setting(&conn, SETTING_LFM_LOVE).as_deref() == Some("1"),
            lfm_error: None,
            lb_account: setting(&conn, SETTING_LB_ACCOUNT).and_then(|s| serde_json::from_str(&s).ok()),
            lb_scrobble: setting(&conn, SETTING_LB_SCROBBLE).as_deref() != Some("0"),
            lb_error: None,
        }));
        let (tx, rx) = mpsc::channel();
        let worker_shared = shared.clone();
        std::thread::Builder::new()
            .name("scrobble".into())
            .spawn(move || worker(conn, rx, worker_shared))
            .map_err(|e| e.to_string())?;
        let me = Self { tx: Mutex::new(tx), shared, db_path, lfm_config_path };
        me.send(Msg::Flush);
        Ok(me)
    }

    fn send(&self, msg: Msg) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(msg);
        }
    }

    pub fn now_playing(&self, track: TrackInfo) {
        self.send(Msg::NowPlaying(track));
    }

    pub fn scrobble(&self, track: TrackInfo, started_at: i64) {
        self.send(Msg::Scrobble(track, started_at));
    }

    /// Called when a rating changes to or from 5 stars (Last.fm only).
    pub fn love(&self, track: TrackInfo, love: bool) {
        self.send(Msg::Love(track, love));
    }

    fn pending(&self, service: Service) -> usize {
        db::open(&self.db_path).ok().and_then(|c| queue::pending(&c, service).ok()).unwrap_or(0)
    }

    fn lastfm_status(&self) -> LastFmStatus {
        let pending = self.pending(Service::LastFm);
        let s = self.shared.lock().expect("scrobble state");
        LastFmStatus {
            configured: s.lfm_creds.is_some(),
            config_path: self.lfm_config_path.to_string_lossy().into_owned(),
            user: s.lfm_session.as_ref().map(|x| x.name.clone()),
            pending,
            scrobbling: s.lfm_scrobble,
            love_sync: s.lfm_love,
            last_error: s.lfm_error.clone(),
        }
    }

    fn listenbrainz_status(&self) -> ListenBrainzStatus {
        let pending = self.pending(Service::ListenBrainz);
        let s = self.shared.lock().expect("scrobble state");
        ListenBrainzStatus {
            user: s.lb_account.as_ref().map(|a| a.user.clone()),
            pending,
            scrobbling: s.lb_scrobble,
            last_error: s.lb_error.clone(),
        }
    }

    fn lfm_credentials(&self) -> Result<Credentials, String> {
        self.shared
            .lock()
            .expect("scrobble state")
            .lfm_creds
            .clone()
            .ok_or_else(|| crate::errors::err0("lastfm.not_configured"))
    }

    fn with_db<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        let conn = db::open(&self.db_path).map_err(|e| e.to_string())?;
        f(&conn).map_err(|e| e.to_string())
    }
}

/// Background thread: sends "now playing" and love right away, the queues when possible.
fn worker(conn: Connection, rx: Receiver<Msg>, shared: Arc<Mutex<Shared>>) {
    let mut next_flush = Instant::now();
    let mut retry = RETRY_MIN;
    loop {
        let wait = next_flush.saturating_duration_since(Instant::now()).max(Duration::from_millis(50));
        let msg = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let (lfm, lb, lfm_love) = {
            let s = shared.lock().expect("scrobble state");
            let lfm = s.lfm_creds.clone().zip(s.lfm_session.clone()).filter(|_| s.lfm_scrobble);
            let lb = s.lb_account.clone().filter(|_| s.lb_scrobble);
            (lfm, lb, s.lfm_love && s.lfm_creds.is_some() && s.lfm_session.is_some())
        };
        // Flush requested explicitly ("Jetzt senden", sign-in): ignore the retry wait.
        let forced = matches!(msg, Some(Msg::Flush));
        match msg {
            Some(Msg::NowPlaying(t)) => {
                // Failures are shown in the settings (they would otherwise go unnoticed).
                if let Some((c, s)) = &lfm {
                    let result = Api::new(c.clone(), HttpTransport::new()).update_now_playing(&s.key, &t);
                    if let Err(e) = &result {
                        eprintln!("last.fm now playing failed: {e}");
                    }
                    shared.lock().expect("scrobble state").lfm_error = result.err().map(|e| crate::errors::err("scrobble.now_playing", e));
                }
                if let Some(a) = &lb {
                    let result = ListenBrainz { token: a.token.clone(), http: UreqHttp::new() }.playing_now(&t);
                    if let Err(e) = &result {
                        eprintln!("listenbrainz playing now failed: {e:?}");
                    }
                    shared.lock().expect("scrobble state").lb_error = result.err().map(|e| crate::errors::err("scrobble.now_playing", e.message()));
                }
                continue;
            }
            Some(Msg::Love(t, on)) => {
                if lfm_love {
                    let s = shared.lock().expect("scrobble state");
                    if let (Some(c), Some(sess)) = (s.lfm_creds.clone(), s.lfm_session.clone()) {
                        drop(s);
                        let _ = Api::new(c, HttpTransport::new()).love(&sess.key, &t.artist, &t.title, on);
                    }
                }
                continue;
            }
            Some(Msg::Scrobble(t, at)) => {
                // Collected even when offline; skipped only for services that are off or signed out.
                if lfm.is_some() {
                    let _ = queue::enqueue(&conn, Service::LastFm, &t, at);
                }
                if lb.is_some() {
                    let _ = queue::enqueue(&conn, Service::ListenBrainz, &t, at);
                }
                if lfm.is_none() && lb.is_none() {
                    continue;
                }
                next_flush = Instant::now();
            }
            Some(Msg::Flush) | None => {}
        }
        if Instant::now() < next_flush && !forced {
            continue;
        }

        let mut needs_retry = false;
        if let Some((c, s)) = lfm {
            let api = Api::new(c, HttpTransport::new());
            let outcome = queue::flush(&conn, Service::LastFm, &LastFmSink { api: &api, session_key: &s.key });
            needs_retry |= apply(&conn, &shared, Service::LastFm, outcome);
        }
        if let Some(a) = lb {
            let outcome = queue::flush(&conn, Service::ListenBrainz, &ListenBrainz { token: a.token, http: UreqHttp::new() });
            needs_retry |= apply(&conn, &shared, Service::ListenBrainz, outcome);
        }
        if needs_retry {
            next_flush = Instant::now() + retry;
            retry = (retry * 2).min(RETRY_MAX);
        } else {
            retry = RETRY_MIN;
            next_flush = Instant::now() + IDLE_CHECK;
        }
    }
}

/// Stores the result of a flush in the shared state. Returns true if a retry is needed.
fn apply(conn: &Connection, shared: &Mutex<Shared>, service: Service, outcome: rusqlite::Result<FlushOutcome>) -> bool {
    let mut st = shared.lock().expect("scrobble state");
    let (error, retry, signed_out) = match outcome {
        Ok(FlushOutcome::Done { .. }) => (None, false, false),
        Ok(FlushOutcome::RetryLater { error, .. }) => (Some(error), true, false),
        Ok(FlushOutcome::SignedOut { error }) => (Some(format!("{error}. Bitte neu verbinden.")), false, true),
        Err(e) => (Some(e.to_string()), true, false),
    };
    match service {
        Service::LastFm => {
            st.lfm_error = error;
            if signed_out {
                st.lfm_session = None;
                let _ = set_setting(conn, SETTING_LFM_SESSION, None);
            }
        }
        Service::ListenBrainz => {
            st.lb_error = error;
            if signed_out {
                st.lb_account = None;
                let _ = set_setting(conn, SETTING_LB_ACCOUNT, None);
            }
        }
    }
    retry
}

// ---- Tauri commands: ListenBrainz ----

#[tauri::command]
pub fn listenbrainz_status(sc: State<'_, Scrobbler>) -> ListenBrainzStatus {
    sc.listenbrainz_status()
}

/// Checks the token with ListenBrainz and stores it.
#[tauri::command]
pub async fn listenbrainz_connect(token: String, sc: State<'_, Scrobbler>) -> Result<ListenBrainzStatus, String> {
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err(crate::errors::err0("listenbrainz.token_missing"));
    }
    let t = token.clone();
    let user = tauri::async_runtime::spawn_blocking(move || ListenBrainz { token: t, http: UreqHttp::new() }.validate())
        .await
        .map_err(|e| e.to_string())??;
    let account = LbAccount { user, token };
    sc.with_db(|c| set_setting(c, SETTING_LB_ACCOUNT, Some(&serde_json::to_string(&account).expect("account json"))))?;
    {
        let mut s = sc.shared.lock().expect("scrobble state");
        s.lb_account = Some(account);
        s.lb_error = None;
    }
    sc.send(Msg::Flush);
    Ok(sc.listenbrainz_status())
}

#[tauri::command]
pub fn listenbrainz_disconnect(sc: State<'_, Scrobbler>) -> Result<ListenBrainzStatus, String> {
    sc.with_db(|c| set_setting(c, SETTING_LB_ACCOUNT, None))?;
    sc.shared.lock().expect("scrobble state").lb_account = None;
    Ok(sc.listenbrainz_status())
}

#[tauri::command]
pub fn listenbrainz_set_scrobbling(scrobbling: bool, sc: State<'_, Scrobbler>) -> Result<ListenBrainzStatus, String> {
    sc.with_db(|c| set_setting(c, SETTING_LB_SCROBBLE, Some(if scrobbling { "1" } else { "0" })))?;
    sc.shared.lock().expect("scrobble state").lb_scrobble = scrobbling;
    Ok(sc.listenbrainz_status())
}

/// Opens a web page (token page, Last.fm API page) in the browser.
#[tauri::command]
pub fn open_external(url: String, app: AppHandle) -> Result<(), String> {
    const ALLOWED: [&str; 10] = [
        "https://listenbrainz.org/",
        "https://www.last.fm/",
        "https://musicbrainz.org/",
        "https://www.discogs.com/",
        // "About BeSide": project page and data sources.
        "https://github.com/ctrl-alt-del-Till/beside",
        "https://lrclib.net/",
        "https://www.wikidata.org/",
        "https://www.wikipedia.org/",
        "https://creativecommons.org/",
        "https://tauri.app/",
    ];
    if !ALLOWED.iter().any(|p| url.starts_with(p)) {
        return Err(crate::errors::err0("scrobble.url_refused"));
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

// ---- Tauri commands: Last.fm ----

#[tauri::command]
pub fn lastfm_status(sc: State<'_, Scrobbler>) -> LastFmStatus {
    sc.lastfm_status()
}

#[tauri::command]
pub fn lastfm_reload(sc: State<'_, Scrobbler>) -> LastFmStatus {
    sc.shared.lock().expect("scrobble state").lfm_creds = load_credentials(&sc.lfm_config_path);
    sc.lastfm_status()
}

/// Step 1: get a token and open the Last.fm confirmation page in the browser.
#[tauri::command]
pub async fn lastfm_begin_auth(app: AppHandle, sc: State<'_, Scrobbler>) -> Result<String, String> {
    let creds = sc.lfm_credentials()?;
    let (token, url) = tauri::async_runtime::spawn_blocking(move || {
        let api = Api::new(creds, HttpTransport::new());
        api.get_token().map(|t| {
            let url = api.auth_url(&t);
            (t, url)
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())?;
    Ok(token)
}

/// Step 2 (polled): `None` while the user has not confirmed yet, the user name once signed in.
#[tauri::command]
pub async fn lastfm_finish_auth(token: String, sc: State<'_, Scrobbler>) -> Result<Option<String>, String> {
    let creds = sc.lfm_credentials()?;
    let result = tauri::async_runtime::spawn_blocking(move || Api::new(creds, HttpTransport::new()).get_session(&token))
        .await
        .map_err(|e| e.to_string())?;
    match result {
        Ok(session) => {
            sc.with_db(|c| set_setting(c, SETTING_LFM_SESSION, Some(&serde_json::to_string(&session).expect("session json"))))?;
            let name = session.name.clone();
            {
                let mut s = sc.shared.lock().expect("scrobble state");
                s.lfm_session = Some(session);
                s.lfm_error = None;
            }
            sc.send(Msg::Flush);
            Ok(Some(name))
        }
        Err(e) if e.is_unconfirmed_token() => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub fn lastfm_logout(sc: State<'_, Scrobbler>) -> Result<LastFmStatus, String> {
    sc.with_db(|c| set_setting(c, SETTING_LFM_SESSION, None))?;
    sc.shared.lock().expect("scrobble state").lfm_session = None;
    Ok(sc.lastfm_status())
}

#[tauri::command]
pub fn lastfm_set_options(scrobbling: bool, love_sync: bool, sc: State<'_, Scrobbler>) -> Result<LastFmStatus, String> {
    sc.with_db(|c| {
        set_setting(c, SETTING_LFM_SCROBBLE, Some(if scrobbling { "1" } else { "0" }))?;
        set_setting(c, SETTING_LFM_LOVE, Some(if love_sync { "1" } else { "0" }))
    })?;
    {
        let mut s = sc.shared.lock().expect("scrobble state");
        s.lfm_scrobble = scrobbling;
        s.lfm_love = love_sync;
    }
    Ok(sc.lastfm_status())
}

/// Opens the folder that holds `lastfm.json`.
#[tauri::command]
pub fn lastfm_open_config_folder(app: AppHandle, sc: State<'_, Scrobbler>) -> Result<(), String> {
    let dir = sc.lfm_config_path.parent().ok_or("no parent folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

/// Sends all waiting scrobbles now (both services).
#[tauri::command]
pub fn scrobble_flush(sc: State<'_, Scrobbler>) {
    sc.send(Msg::Flush);
}
