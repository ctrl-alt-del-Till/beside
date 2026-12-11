//! System media controls (media keys, Windows media overlay, macOS Now Playing).
//!
//! `MediaControls` is not thread-safe and on macOS must live on the main thread, so it is kept
//! in a main-thread `thread_local` and every update is scheduled with `run_on_main_thread`.

use crate::library::{Library, covers};
use crate::playback::{Command, Player, PlayerState, Status};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
use std::cell::RefCell;
use std::time::Duration;
use tauri::{AppHandle, Manager};

struct Controls {
    inner: MediaControls,
    /// Track whose metadata is currently shown, to skip redundant updates.
    track_id: Option<i64>,
}

thread_local! {
    static CONTROLS: RefCell<Option<Controls>> = const { RefCell::new(None) };
}

/// Call on the main thread once the main window exists.
pub fn init(app: &AppHandle) {
    let hwnd = window_handle(app);
    let config = PlatformConfig { display_name: "BeSide", dbus_name: "beside", hwnd };
    let mut controls = match MediaControls::new(config) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("media controls unavailable: {err:?}");
            return;
        }
    };
    let handle = app.clone();
    let attached = controls.attach(move |event| {
        let player = handle.state::<Player>();
        let status = player.state().status;
        let cmd = match event {
            MediaControlEvent::Toggle => Some(Command::Toggle),
            MediaControlEvent::Play if status != Status::Playing => Some(Command::Toggle),
            MediaControlEvent::Pause if status == Status::Playing => Some(Command::Toggle),
            MediaControlEvent::Next => Some(Command::Next),
            MediaControlEvent::Previous => Some(Command::Previous),
            MediaControlEvent::Stop => Some(Command::Stop),
            MediaControlEvent::SetPosition(MediaPosition(pos)) => Some(Command::Seek(pos.as_millis() as u64)),
            _ => None,
        };
        if let Some(cmd) = cmd {
            player.send(cmd);
        }
    });
    if let Err(err) = attached {
        eprintln!("media controls attach failed: {err:?}");
        return;
    }
    CONTROLS.with(|c| *c.borrow_mut() = Some(Controls { inner: controls, track_id: None }));
}

/// Mirrors the player state into the system controls. Callable from any thread.
pub fn update(app: &AppHandle, state: &PlayerState) {
    // The player may report before the library is managed (app start): nothing to show yet.
    let Some(lib) = app.try_state::<Library>() else { return };
    let cover_dir = lib.cover_dir.clone();
    let state = state.clone();
    let _ = app.run_on_main_thread(move || {
        CONTROLS.with(|c| {
            let mut guard = c.borrow_mut();
            let Some(controls) = guard.as_mut() else { return };
            let track_id = state.track.as_ref().map(|t| t.id);
            if track_id != controls.track_id {
                controls.track_id = track_id;
                if let Some(t) = &state.track {
                    let cover = t.cover.as_ref().map(|key| {
                        let path = covers::file_path(&cover_dir, key, "l");
                        format!("file://{}", path.to_string_lossy().replace('\\', "/"))
                    });
                    let _ = controls.inner.set_metadata(MediaMetadata {
                        title: Some(&t.title),
                        artist: Some(&t.artist),
                        album: Some(&t.album),
                        cover_url: cover.as_deref(),
                        duration: Some(Duration::from_millis(t.duration_ms)),
                    });
                }
            }
            let progress = Some(MediaPosition(Duration::from_millis(state.position_ms)));
            let playback = match state.status {
                Status::Playing => MediaPlayback::Playing { progress },
                Status::Paused => MediaPlayback::Paused { progress },
                Status::Stopped => MediaPlayback::Stopped,
            };
            let _ = controls.inner.set_playback(playback);
        });
    });
}

#[cfg(target_os = "windows")]
fn window_handle(app: &AppHandle) -> Option<*mut std::ffi::c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let window = app.get_webview_window("main")?;
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut std::ffi::c_void),
        _ => None,
    }
}

#[cfg(not(target_os = "windows"))]
fn window_handle(_app: &AppHandle) -> Option<*mut std::ffi::c_void> {
    None
}
