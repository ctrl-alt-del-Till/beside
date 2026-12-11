//! Playback: queue, gapless decoding, ReplayGain and output. Runs on its own thread;
//! the rest of the app talks to it through `Player`.

pub mod convert;
pub(crate) mod decoder;
pub mod dsd;
pub mod eq;
mod engine;
mod output;
#[cfg(target_os = "macos")]
mod output_coreaudio;
#[cfg(windows)]
mod output_wasapi;
pub use output::{DeviceInfo, list_devices};
pub mod spectrum;
pub mod tracker;

use convert::{ReplayGain, ReplayGainMode};
use serde::Serialize;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

pub const EVENT_STATE: &str = "player://state";
pub const EVENT_POSITION: &str = "player://position";
pub const EVENT_PLAYED: &str = "player://played";
pub const EVENT_SPECTRUM: &str = "player://spectrum";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayableTrack {
    pub id: i64,
    #[serde(skip)]
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_id: Option<i64>,
    pub duration_ms: u64,
    pub format: String,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    /// Cover cache key of the album.
    pub cover: Option<String>,
    /// Explicit lyrics (shows the "E" badge).
    pub explicit: bool,
    #[serde(skip)]
    pub replay_gain: ReplayGain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    pub status: Status,
    pub track: Option<PlayableTrack>,
    pub index: Option<usize>,
    pub queue_len: usize,
    /// Changes whenever the queue's content changes (fetch it with `Player::queue`).
    pub queue_rev: u64,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub replay_gain: ReplayGainMode,
    pub error: Option<String>,
    /// What happens to the sound on its way to the device; None while no device is open.
    pub signal: Option<SignalPath>,
    /// Volume held at 100 % (exclusive mode with fixed volume, or DoP): the slider is disabled.
    pub volume_fixed: bool,
}

/// The way from the file to the device, for the signal path view.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SignalPath {
    pub format: String,
    pub source_rate: Option<u32>,
    pub source_bits: Option<u8>,
    /// DSD converted to PCM at this rate (None for PCM files).
    pub dsd_pcm_rate: Option<u32>,
    /// The track is converted to the device's sample rate.
    pub resampled: bool,
    /// ReplayGain applied, in dB (None when off or no gain in the tags).
    pub replay_gain_db: Option<f32>,
    pub eq: bool,
    /// Volume below 100 %.
    pub attenuated: bool,
    pub device: String,
    pub output_rate: u32,
    pub output_channels: usize,
    pub output_format: String,
    /// The device is used exclusively (no system mixer).
    pub exclusive: bool,
    /// DSD goes out as DoP (native DSD at the DAC).
    pub dop: bool,
    /// Exclusive and nothing changes the samples.
    pub bit_perfect: bool,
    /// Exclusive mode was wanted but the device refused (error code), so shared mode is used.
    pub exclusive_error: Option<String>,
}

pub enum Command {
    Play { tracks: Vec<PlayableTrack>, start: usize },
    Enqueue(Vec<PlayableTrack>),
    /// Shows a saved queue after a restart, stopped at `position_ms` of `index`.
    Restore { tracks: Vec<PlayableTrack>, index: usize, position_ms: u64 },
    Toggle,
    Next,
    Previous,
    JumpTo(usize),
    Seek(u64),
    Volume(f32),
    ReplayGain(ReplayGainMode),
    /// Spectrum frames on/off (off when the analyser is hidden: no work then).
    Spectrum(bool),
    Equalizer(eq::EqSettings),
    /// Output device id (`list_devices`); None for the system default.
    Device(Option<String>),
    /// Exclusive mode, DSD as DoP, volume fixed at 100 % in exclusive mode.
    OutputMode { exclusive: bool, dop: bool, fixed_volume: bool },
    Stop,
}

pub enum PlayerEvent {
    State(Box<PlayerState>),
    Position(u64),
    /// A track counts as played (see `tracker`); `at` is the unix time it started.
    Played { track_id: i64, at: i64 },
    /// A track starts from the beginning (for "now playing").
    Started { track_id: i64 },
    /// Band levels 0–255 (see `spectrum::BANDS`), about 30 per second while playing.
    Spectrum(Vec<u8>),
}

pub struct Player {
    tx: Mutex<Sender<Command>>,
    snapshot: Arc<Mutex<PlayerState>>,
    queue: Arc<Mutex<Vec<PlayableTrack>>>,
}

impl Player {
    pub fn start(volume: f32, replay_gain: ReplayGainMode, emit: impl Fn(PlayerEvent) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let snapshot = Arc::new(Mutex::new(PlayerState { volume, replay_gain, ..Default::default() }));
        let queue = Arc::new(Mutex::new(Vec::new()));
        let (snap, q) = (snapshot.clone(), queue.clone());
        std::thread::Builder::new()
            .name("playback".into())
            .spawn(move || engine::Engine::new(rx, Box::new(emit), snap, q, volume, replay_gain).run())
            .expect("failed to spawn playback thread");
        Self { tx: Mutex::new(tx), snapshot, queue }
    }

    pub fn send(&self, cmd: Command) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(cmd);
        }
    }

    pub fn state(&self) -> PlayerState {
        self.snapshot.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// The whole queue (played, current and upcoming tracks).
    pub fn queue(&self) -> Vec<PlayableTrack> {
        self.queue.lock().map(|q| q.clone()).unwrap_or_default()
    }
}
