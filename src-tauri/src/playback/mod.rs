//! Playback: queue, gapless decoding, ReplayGain and output. Runs on its own thread;
//! the rest of the app talks to it through `Player`.

pub mod convert;
pub(crate) mod decoder;
pub mod dsd;
pub mod eq;
mod engine;
pub use engine::MAX_CROSSFADE_MS;
mod output;
#[cfg(target_os = "macos")]
mod output_coreaudio;
#[cfg(windows)]
mod output_wasapi;
pub use output::{DeviceInfo, device_name, list_devices};
pub mod spectrum;
pub mod tracker;

use convert::{ReplayGain, ReplayGainConfig, ReplayGainMode};
use serde::Serialize;
use std::path::Path;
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
    /// Appended by AutoMix (labelled in the queue).
    pub automix: bool,
    /// Internet radio: no length, no seeking, titles come from the stream.
    pub live: bool,
    #[serde(skip)]
    pub replay_gain: ReplayGain,
    /// Navidrome copy of a local track, played when the file cannot be reached.
    #[serde(skip)]
    pub fallback: Option<String>,
}

impl PlayableTrack {
    /// What to open: the file, or its Navidrome copy if the file is not there.
    pub fn media_path(&self) -> &Path {
        match &self.fallback {
            Some(f) if !crate::navidrome::is_remote(&self.path) && !Path::new(&self.path).exists() => Path::new(f),
            _ => Path::new(&self.path),
        }
    }
}

/// A file or a Navidrome stream, as a seekable source for the decoders.
/// Bumped whenever the player starts something else (see `Player::send`): network sources
/// (radio, Navidrome) that are still connecting or waiting for data give up at once, so the
/// playback thread is never stuck behind a slow server.
static STREAM_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn interrupt_streams() {
    STREAM_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

pub fn stream_generation() -> u64 {
    STREAM_GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

/// Waits of network sources are cut into slices this long, to notice an interrupt quickly.
pub const WAIT_SLICE: std::time::Duration = std::time::Duration::from_millis(100);

pub fn open_media(path: &Path) -> Result<Box<dyn symphonia::core::io::MediaSource>, String> {
    let text = path.to_string_lossy();
    if text.starts_with("radio:") {
        return Ok(Box::new(crate::radio::open(&text)?));
    }
    if let Some(id) = crate::navidrome::song_id(&text) {
        let config = crate::navidrome::current().ok_or_else(|| crate::errors::err0("navidrome.not_connected"))?;
        return Ok(Box::new(crate::navidrome::stream::HttpSource::open(&config.stream_url(id))?));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Box::new(file))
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
    /// BeSide's own loudness measurement wins over the ReplayGain tags.
    pub replay_gain_prefer_measured: bool,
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
    /// The ReplayGain value comes from BeSide's own measurement, not from the tags.
    pub replay_gain_measured: bool,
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
    ReplayGain(ReplayGainConfig),
    /// Spectrum frames on/off (off when the analyser is hidden: no work then).
    Spectrum(bool),
    Equalizer(eq::EqSettings),
    /// Output device id (`list_devices`); None for the system default.
    Device(Option<String>),
    /// Exclusive mode, DSD as DoP, volume fixed at 100 % in exclusive mode.
    OutputMode { exclusive: bool, dop: bool, fixed_volume: bool },
    /// Crossfade between tracks of different albums in ms (0 = off, gapless).
    Crossfade(u32),
    Stop,
}

pub enum PlayerEvent {
    State(Box<PlayerState>),
    Position(u64),
    /// A track counts as played (see `tracker`); `at` is the unix time it started.
    Played { track_id: i64, at: i64 },
    /// The user skipped a track with "Next" before it counted as played.
    Skipped { track_id: i64 },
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
    pub fn start(volume: f32, replay_gain: ReplayGainConfig, emit: impl Fn(PlayerEvent) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let snapshot = Arc::new(Mutex::new(PlayerState { volume, replay_gain: replay_gain.mode, replay_gain_prefer_measured: replay_gain.prefer_measured, ..Default::default() }));
        let queue = Arc::new(Mutex::new(Vec::new()));
        let (snap, q) = (snapshot.clone(), queue.clone());
        std::thread::Builder::new()
            .name("playback".into())
            .spawn(move || engine::Engine::new(rx, Box::new(emit), snap, q, volume, replay_gain).run())
            .expect("failed to spawn playback thread");
        Self { tx: Mutex::new(tx), snapshot, queue }
    }

    pub fn send(&self, cmd: Command) {
        // Something else starts: a stream still connecting or stalled gives up at once, so the
        // playback thread is free for this command.
        if matches!(cmd, Command::Play { .. } | Command::Restore { .. } | Command::Next | Command::Previous | Command::JumpTo(_) | Command::Stop) {
            interrupt_streams();
        }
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
