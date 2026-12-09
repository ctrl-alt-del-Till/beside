//! Tauri commands for playback. Volume and ReplayGain mode are remembered in the settings table.

use crate::library::Library;
use crate::playback::convert::ReplayGainMode;
use crate::playback::{Command, PlayableTrack, Player, PlayerState};
use tauri::State;

pub const SETTING_VOLUME: &str = "player.volume";
pub const SETTING_REPLAY_GAIN: &str = "player.replay_gain";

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

/// Spectrum frames on or off (the analyser in the player bar is hidden or switched off).
#[tauri::command]
pub fn player_set_spectrum(enabled: bool, player: State<'_, Player>) {
    player.send(Command::Spectrum(enabled));
}

#[tauri::command]
pub fn player_stop(player: State<'_, Player>) {
    player.send(Command::Stop);
}
