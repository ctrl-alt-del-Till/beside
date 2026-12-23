//! Files opened from Explorer/Finder ("Open with", double-click, drag onto the app icon).
//! Library tracks play as they are; other files play without being added to the library.
//! They get negative ids, so play counts and ratings never touch them, but they are scrobbled.

use crate::library::Library;
use crate::library::tags;
use crate::playback::convert::ReplayGain;
use crate::playback::{Command, PlayableTrack, Player};
use crate::scrobble::TrackInfo;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};
use tauri::{AppHandle, Manager};

/// Files outside the library that were opened in this session, by their (negative) id.
pub struct ExternalTracks {
    next_id: AtomicI64,
    infos: Mutex<HashMap<i64, TrackInfo>>,
}

impl Default for ExternalTracks {
    fn default() -> Self {
        Self { next_id: AtomicI64::new(-1), infos: Mutex::new(HashMap::new()) }
    }
}

impl ExternalTracks {
    /// Scrobble data for an external track.
    pub fn info(&self, id: i64) -> Option<TrackInfo> {
        self.infos.lock().ok()?.get(&id).cloned()
    }

    fn register(&self, path: &Path) -> Option<PlayableTrack> {
        let meta = tags::read(path).ok()?;
        let id = self.next_id.fetch_sub(1, Ordering::SeqCst);
        let title = if meta.title.is_empty() {
            path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            meta.title.clone()
        };
        let info = TrackInfo {
            artist: meta.artist.clone(),
            title: title.clone(),
            album: meta.album.clone(),
            album_artist: meta.album_artist.clone(),
            duration_s: meta.duration_ms / 1000,
        };
        if let Ok(mut infos) = self.infos.lock() {
            infos.insert(id, info);
        }
        Some(PlayableTrack {
            id,
            path: path.to_string_lossy().into_owned(),
            title,
            artist: meta.artist,
            album: meta.album,
            album_id: None,
            fallback: None,
            duration_ms: meta.duration_ms,
            format: meta.format,
            cover: None,
            explicit: meta.explicit,
            automix: false,
            live: false,
            sample_rate: meta.sample_rate,
            bit_depth: meta.bit_depth,
            replay_gain: ReplayGain {
                track_gain: meta.rg_track_gain,
                track_peak: meta.rg_track_peak,
                album_gain: meta.rg_album_gain,
                album_peak: meta.rg_album_peak,
                ..Default::default()
            },
        })
    }
}

/// Supported audio files among command-line arguments (relative ones resolved against `cwd`).
pub fn files_from_args(args: impl IntoIterator<Item = String>, cwd: &Path) -> Vec<PathBuf> {
    args.into_iter()
        .filter(|a| !a.starts_with('-'))
        .map(|a| {
            let p = PathBuf::from(a);
            if p.is_absolute() { p } else { cwd.join(p) }
        })
        .filter(|p| tags::is_supported(p) && p.is_file())
        .collect()
}

/// Plays the files in the given order, replacing the queue, and brings the window to the front.
pub fn open_files(app: &AppHandle, files: Vec<PathBuf>) {
    if files.is_empty() {
        return;
    }
    let (Some(lib), Some(player), Some(external)) =
        (app.try_state::<Library>(), app.try_state::<Player>(), app.try_state::<ExternalTracks>())
    else {
        return;
    };
    let mut tracks = Vec::with_capacity(files.len());
    for file in &files {
        let in_library = lib.track_id_by_path(file).and_then(|id| lib.tracks_by_ids(&[id]).ok()).and_then(|mut t| t.pop());
        if let Some(track) = in_library.or_else(|| external.register(file)) {
            tracks.push(track);
        }
    }
    if !tracks.is_empty() {
        player.send(Command::Play { tracks, start: 0 });
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_keep_existing_audio_files_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.flac"), b"x").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        let args = ["--flag", "a.flac", "notes.txt", "missing.mp3"].map(String::from);
        assert_eq!(files_from_args(args, dir.path()), vec![dir.path().join("a.flac")]);
    }

    #[test]
    fn external_ids_are_negative_and_distinct() {
        let ext = ExternalTracks::default();
        let a = ext.next_id.fetch_sub(1, Ordering::SeqCst);
        let b = ext.next_id.fetch_sub(1, Ordering::SeqCst);
        assert!(a < 0 && b < a);
    }
}
