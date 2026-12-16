//! Tauri commands for playback. Volume and ReplayGain mode are remembered in the settings table.

use crate::library::Library;
use crate::playback::convert::ReplayGainMode;
use crate::playback::eq::EqSettings;
use crate::playback::{Command, PlayableTrack, Player, PlayerState};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager, State};

pub const SETTING_VOLUME: &str = "player.volume";
pub const SETTING_REPLAY_GAIN: &str = "player.replay_gain";
const SETTING_EXCLUSIVE: &str = "player.exclusive";
const SETTING_DOP: &str = "player.dsd_dop";
const SETTING_FIXED_VOLUME: &str = "player.fixed_volume";

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputMode {
    pub exclusive: bool,
    /// DSD as DoP (only in exclusive mode).
    pub dop: bool,
    /// Volume fixed at 100 % in exclusive mode.
    pub fixed_volume: bool,
}

pub fn load_output_mode(lib: &Library) -> OutputMode {
    let flag = |key: &str, default: bool| lib.setting(key).map_or(default, |v| v == "1");
    OutputMode { exclusive: flag(SETTING_EXCLUSIVE, false), dop: flag(SETTING_DOP, false), fixed_volume: flag(SETTING_FIXED_VOLUME, true) }
}

pub fn output_mode_command(m: OutputMode) -> Command {
    Command::OutputMode { exclusive: m.exclusive, dop: m.dop, fixed_volume: m.fixed_volume }
}

#[tauri::command]
pub fn player_get_output_mode(lib: State<'_, Library>) -> OutputMode {
    load_output_mode(&lib)
}

#[tauri::command]
pub fn player_set_output_mode(mode: OutputMode, lib: State<'_, Library>, player: State<'_, Player>) -> Result<(), String> {
    player.send(output_mode_command(mode));
    let b = |v: bool| if v { "1" } else { "0" };
    lib.set_setting(SETTING_EXCLUSIVE, b(mode.exclusive))?;
    lib.set_setting(SETTING_DOP, b(mode.dop))?;
    lib.set_setting(SETTING_FIXED_VOLUME, b(mode.fixed_volume))
}

/// Output device id; empty for the system default.
const SETTING_DEVICE: &str = "player.device";
/// Equalizer settings as JSON.
const SETTING_EQ: &str = "player.eq";
const SETTING_CROSSFADE: &str = "player.crossfade_ms";
/// Track ids of the queue, comma-separated; only rewritten when the queue changes.
const SETTING_SESSION_QUEUE: &str = "player.session.queue";
/// `<index>:<position ms>` of the current track.
const SETTING_SESSION_POSITION: &str = "player.session.position";

/// Remembers the queue across restarts. Holds the queue revision last written, so a long
/// queue (e.g. "play all") is not rewritten on every pause or track change.
#[derive(Default)]
pub struct SessionSaver {
    saved_rev: std::sync::Mutex<Option<u64>>,
}

impl SessionSaver {
    pub fn save(&self, lib: &Library, player: &Player) {
        let state = player.state();
        let Ok(mut saved_rev) = self.saved_rev.lock() else { return };
        if *saved_rev != Some(state.queue_rev) {
            // Files opened from outside the library (negative ids) are not restored.
            let ids: Vec<String> = player.queue().iter().filter(|t| t.id > 0).map(|t| t.id.to_string()).collect();
            if lib.set_setting(SETTING_SESSION_QUEUE, &ids.join(",")).is_err() {
                return;
            }
            *saved_rev = Some(state.queue_rev);
        }
        // The index counts library tracks only, matching the ids saved above.
        let index = state.index.map(|i| player.queue().iter().take(i).filter(|t| t.id > 0).count());
        let value = match (index, state.track.as_ref().is_some_and(|t| t.id > 0)) {
            (Some(i), true) => format!("{i}:{}", state.position_ms),
            _ => String::new(),
        };
        let _ = lib.set_setting(SETTING_SESSION_POSITION, &value);
    }
}

/// Puts the saved queue back, stopped at the saved position (nothing plays by itself).
pub fn restore_session(lib: &Library, player: &Player) {
    let ids: Vec<i64> = lib
        .setting(SETTING_SESSION_QUEUE)
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.parse().ok())
        .collect();
    if ids.is_empty() {
        return;
    }
    let (index, position_ms) = parse_position(&lib.setting(SETTING_SESSION_POSITION).unwrap_or_default());
    let Ok(tracks) = lib.tracks_by_ids(&ids) else { return };
    // Tracks deleted meanwhile drop out: keep pointing at the same track if it still exists.
    let saved_id = ids.get(index).copied();
    let (index, position_ms) = match tracks.iter().position(|t| Some(t.id) == saved_id) {
        Some(i) => (i, position_ms),
        None => (index.min(tracks.len().saturating_sub(1)), 0),
    };
    if !tracks.is_empty() {
        player.send(Command::Restore { tracks, index, position_ms });
    }
}

fn parse_position(s: &str) -> (usize, u64) {
    let mut parts = s.split(':');
    let index = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let ms = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (index, ms)
}

#[tauri::command]
pub fn player_state(player: State<'_, Player>) -> PlayerState {
    player.state()
}

#[tauri::command]
pub fn player_queue(player: State<'_, Player>) -> Vec<PlayableTrack> {
    player.queue()
}

#[tauri::command]
pub fn player_play_album(
    album_id: i64,
    start_index: Option<usize>,
    lib: State<'_, Library>,
    player: State<'_, Player>,
) -> Result<(), String> {
    let tracks = lib.album_tracks(album_id)?;
    player.send(Command::Play { tracks, start: start_index.unwrap_or(0) });
    Ok(())
}

#[tauri::command]
pub fn player_play_tracks(
    track_ids: Vec<i64>,
    start_index: Option<usize>,
    lib: State<'_, Library>,
    player: State<'_, Player>,
) -> Result<(), String> {
    let tracks = lib.tracks_by_ids(&track_ids)?;
    player.send(Command::Play { tracks, start: start_index.unwrap_or(0) });
    Ok(())
}

#[tauri::command]
pub fn player_enqueue(track_ids: Vec<i64>, lib: State<'_, Library>, player: State<'_, Player>) -> Result<(), String> {
    let tracks = lib.tracks_by_ids(&track_ids)?;
    player.send(Command::Enqueue(tracks));
    Ok(())
}

#[tauri::command]
pub fn player_toggle(player: State<'_, Player>) {
    player.send(Command::Toggle);
}

#[tauri::command]
pub fn player_next(player: State<'_, Player>) {
    player.send(Command::Next);
}

#[tauri::command]
pub fn player_previous(player: State<'_, Player>) {
    player.send(Command::Previous);
}

#[tauri::command]
pub fn player_seek(position_ms: u64, player: State<'_, Player>) {
    player.send(Command::Seek(position_ms));
}

#[tauri::command]
pub fn player_set_volume(volume: f32, lib: State<'_, Library>, player: State<'_, Player>) -> Result<(), String> {
    let volume = volume.clamp(0.0, 1.0);
    player.send(Command::Volume(volume));
    lib.set_setting(SETTING_VOLUME, &volume.to_string())
}

#[tauri::command]
pub fn player_set_replay_gain(mode: ReplayGainMode, lib: State<'_, Library>, player: State<'_, Player>) -> Result<(), String> {
    player.send(Command::ReplayGain(mode));
    lib.set_setting(SETTING_REPLAY_GAIN, mode.as_str())
}

#[tauri::command]
pub fn player_jump(index: usize, player: State<'_, Player>) {
    player.send(Command::JumpTo(index));
}

pub fn load_device(lib: &Library) -> Option<String> {
    lib.setting(SETTING_DEVICE).filter(|s| !s.is_empty())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputDevices {
    pub devices: Vec<crate::playback::DeviceInfo>,
    /// Name of the system default device.
    pub default_name: Option<String>,
    /// Chosen device id; None for the system default.
    pub selected: Option<String>,
}

// Async: listing devices can take a moment on Windows.
#[tauri::command]
pub async fn player_devices(lib: State<'_, Library>) -> Result<OutputDevices, String> {
    let selected = load_device(&lib);
    let (devices, default_name) = tauri::async_runtime::spawn_blocking(crate::playback::list_devices).await.map_err(|e| e.to_string())?;
    Ok(OutputDevices { devices, default_name, selected })
}

#[tauri::command]
pub fn player_set_device(id: Option<String>, lib: State<'_, Library>, player: State<'_, Player>) -> Result<(), String> {
    let id = id.filter(|s| !s.is_empty());
    player.send(Command::Device(id.clone()));
    lib.set_setting(SETTING_DEVICE, id.as_deref().unwrap_or(""))
}

pub fn load_eq(lib: &Library) -> EqSettings {
    lib.setting(SETTING_EQ).and_then(|v| serde_json::from_str::<EqSettings>(&v).ok()).unwrap_or_default().sanitized()
}

#[tauri::command]
pub fn player_get_eq(lib: State<'_, Library>) -> EqSettings {
    load_eq(&lib)
}

/// New equalizer settings, heard at once. `persist` is false while a slider is dragged
/// (many calls per second) and true when it is let go.
#[tauri::command]
pub fn player_set_eq(settings: EqSettings, persist: bool, lib: State<'_, Library>, player: State<'_, Player>) -> Result<(), String> {
    let settings = settings.sanitized();
    player.send(Command::Equalizer(settings));
    if persist {
        lib.set_setting(SETTING_EQ, &serde_json::to_string(&settings).map_err(|e| e.to_string())?)?;
    }
    Ok(())
}

pub fn load_crossfade(lib: &Library) -> u32 {
    lib.setting(SETTING_CROSSFADE).and_then(|v| v.parse().ok()).unwrap_or(0).min(crate::playback::MAX_CROSSFADE_MS)
}

#[tauri::command]
pub fn player_get_crossfade(lib: State<'_, Library>) -> u32 {
    load_crossfade(&lib)
}

/// Crossfade between tracks of different albums in ms (0 = off).
#[tauri::command]
pub fn player_set_crossfade(ms: u32, lib: State<'_, Library>, player: State<'_, Player>) -> Result<(), String> {
    let ms = ms.min(crate::playback::MAX_CROSSFADE_MS);
    player.send(Command::Crossfade(ms));
    lib.set_setting(SETTING_CROSSFADE, &ms.to_string())
}

/// A fill is running (Started events can come in quick succession).
static AUTOMIX_BUSY: AtomicBool = AtomicBool::new(false);

fn automix_on(lib: &Library) -> bool {
    lib.setting(crate::library::automix::SETTING).as_deref() == Some("1")
}

/// AutoMix: if it is on and `track_id` is the last track of the queue, appends similar tracks.
/// Runs off the playback thread.
pub fn automix_after_start(app: &AppHandle, track_id: i64) {
    let (Some(lib), Some(player)) = (app.try_state::<Library>(), app.try_state::<Player>()) else { return };
    // A radio station plays on by itself.
    if crate::radio::is_radio_track(track_id) || !automix_on(&lib) {
        return;
    }
    let queue = player.queue();
    if queue.last().map(|t| t.id) != Some(track_id) || AUTOMIX_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let seeds: Vec<i64> = queue.iter().rev().take(5).rev().map(|t| t.id).collect();
    let exclude: HashSet<i64> = queue.iter().map(|t| t.id).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let salt = now as u64 ^ (queue.len() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let picked = lib.with_conn(|c| crate::library::automix::pick(c, &seeds, &exclude, now, crate::library::automix::BATCH, salt));
    match picked.and_then(|ids| lib.tracks_by_ids(&ids)) {
        Ok(mut tracks) if !tracks.is_empty() => {
            tracks.iter_mut().for_each(|t| t.automix = true);
            player.send(Command::Enqueue(tracks));
        }
        Ok(_) => {}
        Err(e) => eprintln!("automix: {e}"),
    }
    AUTOMIX_BUSY.store(false, Ordering::SeqCst);
}

#[tauri::command]
pub fn player_get_automix(lib: State<'_, Library>) -> bool {
    automix_on(&lib)
}

/// AutoMix on/off. Switched on during the last track, it fills the queue at once.
#[tauri::command]
pub fn player_set_automix(on: bool, app: AppHandle, lib: State<'_, Library>, player: State<'_, Player>) -> Result<(), String> {
    lib.set_setting(crate::library::automix::SETTING, if on { "1" } else { "0" })?;
    if on && let Some(track) = player.state().track {
        let h = app.clone();
        tauri::async_runtime::spawn_blocking(move || automix_after_start(&h, track.id));
    }
    Ok(())
}

/// Spectrum frames on or off (the analyser in the player bar is hidden or switched off).
#[tauri::command]
pub fn player_set_spectrum(enabled: bool, player: State<'_, Player>) {
    player.send(Command::Spectrum(enabled));
}

#[cfg(test)]
mod tests {
    use super::parse_position;

    #[test]
    fn session_position_parses_and_falls_back() {
        assert_eq!(parse_position("3:61000"), (3, 61_000));
        assert_eq!(parse_position(""), (0, 0));
        assert_eq!(parse_position("x:y"), (0, 0));
    }
}
