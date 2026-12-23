//! The playback thread: owns the output stream, decodes ahead and keeps the ring buffer full.
//!
//! Tracks are decoded back to back into the same stream, so consecutive tracks join without
//! a gap. `Segment`s remember at which output frame each track (or seek position) starts;
//! comparing them with the frames the device has consumed tells what is audible right now.

use crate::util::now;
use super::convert::{RateConverter, ReplayGainConfig, gain_factor, map_channels, pick};
use super::decoder::TrackDecoder;
use super::output::{ExclusiveRequest, Output, Shared};
use super::spectrum::Spectrum;
use super::tracker::PlayTracker;
use super::{Command, PlayableTrack, PlayerEvent, PlayerState, SignalPath, Status};
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const POSITION_INTERVAL: Duration = Duration::from_millis(250);
const SPECTRUM_INTERVAL: Duration = Duration::from_millis(33);
/// "Previous" restarts the current track when it has played longer than this.
const RESTART_THRESHOLD_MS: u64 = 3000;

/// Where a stretch of continuous output starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Output frame (counted like `Shared::consumed`) at which it becomes audible.
    pub at: u64,
    pub index: usize,
    /// Track position at `at`, non-zero after a seek.
    pub offset_ms: u64,
}

/// Drops segments that are already over and returns the audible one.
pub fn advance_segments(segments: &mut VecDeque<Segment>, consumed: u64) -> Option<Segment> {
    while segments.len() > 1 && segments[1].at <= consumed {
        segments.pop_front();
    }
    segments.front().copied()
}

pub fn position_ms(segment: &Segment, consumed: u64, rate: u32) -> u64 {
    segment.offset_ms + consumed.saturating_sub(segment.at) * 1000 / rate.max(1) as u64
}

/// Longest crossfade that can be set.
pub const MAX_CROSSFADE_MS: u32 = 12_000;

/// Mixes the end of one track with the start of the next (equal power: the sum stays as loud).
/// `tail` and `head` are interleaved with `channels`; the result has the length of `tail`, and
/// `head` beyond that is left for the caller. A shorter `head` (very short next track) is padded
/// with silence.
pub fn crossfade_mix(tail: &[f32], head: &[f32], channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    let frames = tail.len() / channels;
    let mut out = Vec::with_capacity(tail.len());
    for f in 0..frames {
        let x = (f as f32 + 0.5) / frames.max(1) as f32 * std::f32::consts::FRAC_PI_2;
        let (fade_out, fade_in) = (x.cos(), x.sin());
        for c in 0..channels {
            let i = f * channels + c;
            out.push(tail[i] * fade_out + head.get(i).copied().unwrap_or(0.0) * fade_in);
        }
    }
    out
}

/// Whether two neighbouring queue entries blend: not within one album (it stays gapless, as
/// mastered), and only with a crossfade set.
pub fn crossfades(a: &PlayableTrack, b: &PlayableTrack, crossfade_ms: u32) -> bool {
    crossfade_ms > 0 && (a.album_id.is_none() || a.album_id != b.album_id)
}

/// Perceived loudness grows roughly with the square of the amplitude.
pub fn volume_curve(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v
}

/// One track's decoding pipeline, already converted to the output format.
struct Source {
    index: usize,
    decoder: TrackDecoder,
    converter: Option<RateConverter>,
    out_channels: usize,
    gain: f32,
    done: bool,
    decoded: Vec<f32>,
    mapped: Vec<f32>,
}

impl Source {
    fn open(index: usize, track: &PlayableTrack, out_rate: u32, out_channels: usize, gain: f32, dop: bool) -> Result<Self, String> {
        let decoder = TrackDecoder::open_with(track.media_path(), dop)?;
        // DoP words must stay untouched.
        let gain = if dop { 1.0 } else { gain };
        let converter = (decoder.sample_rate != out_rate)
            .then(|| RateConverter::new(decoder.sample_rate, out_rate, out_channels))
            .transpose()?;
        Ok(Self { index, decoder, converter, out_channels, gain, done: false, decoded: Vec::new(), mapped: Vec::new() })
    }

    /// Appends the next piece of output samples. Sets `done` at the end of the track.
    fn produce(&mut self, out: &mut Vec<f32>) {
        match self.decoder.next_chunk(&mut self.decoded) {
            Ok(true) => {
                map_channels(&self.decoded, self.decoder.channels, self.out_channels, &mut self.mapped);
                if self.gain != 1.0 {
                    self.mapped.iter_mut().for_each(|s| *s *= self.gain);
                }
                match &mut self.converter {
                    Some(c) => c.process(&self.mapped, out),
                    None => out.extend_from_slice(&self.mapped),
                }
            }
            result => {
                if let Err(err) = result {
                    eprintln!("decode error, skipping rest of track: {err}");
                }
                if let Some(c) = &mut self.converter {
                    c.finish(out);
                }
                self.done = true;
            }
        }
    }
}

pub struct Engine {
    rx: Receiver<Command>,
    emit: Box<dyn Fn(PlayerEvent) + Send>,
    snapshot: Arc<Mutex<PlayerState>>,
    /// Copy of `queue` for the UI, with a revision counter.
    queue_snapshot: Arc<Mutex<Vec<PlayableTrack>>>,
    queue_rev: u64,
    shared: Arc<Shared>,
    output: Option<Output>,
    queue: Vec<PlayableTrack>,
    current: Option<usize>,
    status: Status,
    volume: f32,
    replay_gain: ReplayGainConfig,
    error: Option<String>,
    source: Option<Source>,
    next_source: Option<Source>,
    /// Converted samples waiting for space in the ring buffer.
    pending: Vec<f32>,
    /// Crossfade length (0 = off).
    crossfade_ms: u32,
    /// With a crossfade: the newest output of the current track, held back so its end can be
    /// mixed with the next track's start.
    held: VecDeque<f32>,
    /// Frames pushed into the ring buffer (same counting as `Shared::consumed`).
    written: u64,
    segments: VecDeque<Segment>,
    /// Set when the queue is fully decoded: playback ends when this frame is consumed.
    end_at: Option<u64>,
    last_position: Instant,
    tracker: PlayTracker,
    /// `Shared::consumed` at the last tick, to measure listening time.
    last_consumed: u64,
    spectrum_on: bool,
    eq: super::eq::EqSettings,
    /// Chosen output device id; None for the system default.
    device: Option<String>,
    /// Exclusive mode wanted (Windows: WASAPI exclusive).
    exclusive: bool,
    /// DSD as DoP in exclusive mode (else converted to PCM).
    dop: bool,
    /// Volume stays at 100 % in exclusive mode (turned down at the DAC instead).
    fixed_volume: bool,
    /// The exclusive format the current output was opened for (None: shared mode).
    output_req: Option<ExclusiveRequest>,
    /// Why exclusive mode could not be used for the current track, if it failed.
    exclusive_error: Option<String>,
    /// Exclusive mode, next track needs another format: start it when the current one has played out.
    pending_switch: Option<usize>,
    /// Position of a restored session: where `Toggle` resumes while nothing is decoded yet.
    resume_ms: Option<u64>,
    /// Analyser for the current output's sample rate.
    spectrum: Option<Spectrum>,
    tap_buf: Vec<f32>,
    /// With DoP the tap delivers DSD words: turns them into sound for the analyser.
    dop_monitor: Option<super::dsd::DopMonitor>,
    last_spectrum: Instant,
}

/// The exclusive format a track needs: its own rate and channels (DoP: a sixteenth of the DSD
/// rate). None in shared mode or if the file cannot be read (it is skipped later anyway).
fn exclusive_request(track: &PlayableTrack, exclusive: bool, dop_wanted: bool) -> Option<ExclusiveRequest> {
    // Radio plays shared: probing it would open a second connection.
    if !exclusive || track.live {
        return None;
    }
    let path = track.media_path();
    if super::dsd::is_dsd_path(path) {
        let r = super::dsd::DsdReader::open(path).ok()?;
        return Some(if dop_wanted {
            ExclusiveRequest { rate: r.dsd_rate / 16, channels: r.channels, dop: true }
        } else {
            ExclusiveRequest { rate: super::dsd::pcm_rate(r.dsd_rate), channels: r.channels, dop: false }
        });
    }
    let d = TrackDecoder::open(path).ok()?;
    Some(ExclusiveRequest { rate: d.sample_rate, channels: d.channels, dop: false })
}


impl Engine {
    pub fn new(
        rx: Receiver<Command>,
        emit: Box<dyn Fn(PlayerEvent) + Send>,
        snapshot: Arc<Mutex<PlayerState>>,
        queue_snapshot: Arc<Mutex<Vec<PlayableTrack>>>,
        volume: f32,
        replay_gain: ReplayGainConfig,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        shared.set_volume(volume_curve(volume));
        Self {
            rx,
            emit,
            snapshot,
            queue_snapshot,
            queue_rev: 0,
            shared,
            output: None,
            queue: Vec::new(),
            current: None,
            status: Status::Stopped,
            volume,
            replay_gain,
            error: None,
            source: None,
            next_source: None,
            pending: Vec::new(),
            crossfade_ms: 0,
            held: VecDeque::new(),
            written: 0,
            segments: VecDeque::new(),
            end_at: None,
            last_position: Instant::now(),
            tracker: PlayTracker::default(),
            last_consumed: 0,
            spectrum_on: false,
            eq: super::eq::EqSettings::default(),
            device: None,
            exclusive: false,
            dop: true,
            fixed_volume: true,
            output_req: None,
            exclusive_error: None,
            pending_switch: None,
            resume_ms: None,
            spectrum: None,
            tap_buf: Vec::new(),
            dop_monitor: None,
            last_spectrum: Instant::now(),
        }
    }

    pub fn run(mut self) {
        loop {
            let timeout = if self.status == Status::Playing { Duration::from_millis(10) } else { Duration::from_millis(250) };
            match self.rx.recv_timeout(timeout) {
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            while let Ok(cmd) = self.rx.try_recv() {
                self.handle(cmd);
            }
            if self.status == Status::Playing {
                self.recover_output();
                self.fill();
                self.tick();
            }
        }
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Play { tracks, start } => {
                self.queue = tracks;
                self.queue_changed();
                if start < self.queue.len() {
                    self.start_at(start, 0, false);
                } else {
                    self.stop();
                }
            }
            Command::Restore { tracks, index, position_ms } => {
                // Only shown, nothing is opened yet: the device and decoder start with `Toggle`.
                self.stop();
                self.queue = tracks;
                self.queue_changed();
                if index < self.queue.len() {
                    self.current = Some(index);
                    self.resume_ms = Some(position_ms);
                }
                self.publish();
            }
            Command::Enqueue(tracks) => self.enqueue(tracks),
            Command::Toggle => match self.status {
                Status::Playing => self.set_paused(true),
                Status::Paused => self.set_paused(false),
                Status::Stopped if !self.queue.is_empty() => {
                    let ms = self.resume_ms.unwrap_or(0);
                    self.start_at(self.current.unwrap_or(0), ms, false)
                }
                Status::Stopped => {}
            },
            Command::Next => {
                if self.status != Status::Stopped
                    && let Some(id) = self.tracker.skipped()
                {
                    (self.emit)(PlayerEvent::Skipped { track_id: id });
                }
                match self.current {
                    Some(i) if i + 1 < self.queue.len() => self.start_at(i + 1, 0, self.status == Status::Paused),
                    _ => self.stop(),
                }
            }
            Command::Previous => {
                if let Some(i) = self.current {
                    let target = if self.position() > RESTART_THRESHOLD_MS || i == 0 { i } else { i - 1 };
                    self.start_at(target, 0, self.status == Status::Paused);
                }
            }
            Command::JumpTo(index) if index < self.queue.len() => self.start_at(index, 0, false),
            Command::JumpTo(_) => {}
            Command::Seek(ms) => {
                if let Some(i) = self.current {
                    // A seek continues the same listen (unless playback had ended).
                    let fresh = self.status == Status::Stopped;
                    let paused = self.status != Status::Playing;
                    self.start_at_keep(i, ms, paused, !fresh);
                }
            }
            Command::Volume(v) => {
                self.volume = v.clamp(0.0, 1.0);
                self.apply_volume();
                self.publish();
            }
            Command::OutputMode { exclusive, dop, fixed_volume } => {
                let changed = (self.exclusive, self.dop) != (exclusive, dop);
                (self.exclusive, self.dop, self.fixed_volume) = (exclusive, dop, fixed_volume);
                if changed {
                    self.reopen_output();
                }
                self.apply_volume();
                self.publish();
            }
            Command::ReplayGain(config) => {
                self.replay_gain = config;
                for src in [&mut self.source, &mut self.next_source].into_iter().flatten() {
                    src.gain = gain_factor(&self.queue[src.index].replay_gain, config);
                }
                self.publish();
            }
            Command::Spectrum(on) => {
                self.spectrum_on = on;
                if let Some(s) = &mut self.spectrum {
                    s.clear();
                }
            }
            Command::Equalizer(settings) => {
                self.eq = settings.sanitized();
                if let Some(out) = &mut self.output {
                    out.set_eq(&self.eq);
                }
            }
            Command::Device(id) => {
                if self.device != id {
                    self.device = id;
                    self.reopen_output();
                }
            }
            Command::Crossfade(ms) => self.crossfade_ms = ms.min(MAX_CROSSFADE_MS),
            Command::Stop => self.stop(),
        }
    }

    /// Crossfade in samples for the current output; 0 when off or in exclusive mode (bit-perfect
    /// and DoP must stay untouched).
    fn crossfade_samples(&self) -> usize {
        match &self.output {
            Some(out) if self.crossfade_ms > 0 && self.output_req.is_none() => {
                (out.sample_rate as u64 * self.crossfade_ms as u64 / 1000) as usize * out.channels
            }
            _ => 0,
        }
    }

    /// Volume in the callback: fixed at 100 % for DoP and, if so set, in exclusive mode.
    fn volume_fixed(&self) -> bool {
        self.output_req.is_some_and(|r| r.dop || self.fixed_volume)
    }

    fn apply_volume(&self) {
        self.shared.set_volume(if self.volume_fixed() { 1.0 } else { volume_curve(self.volume) });
    }

    /// Opens the output for track `index`: in exclusive mode at the track's format (reopening if
    /// it differs), falling back to shared mode if the device refuses.
    fn ensure_output(&mut self, index: usize) -> bool {
        let want = exclusive_request(&self.queue[index], self.exclusive, self.dop);
        if self.output.is_some() && want != self.output_req {
            self.output = None;
        }
        if self.output.is_none() {
            self.output_req = want;
            self.exclusive_error = None;
            let mut opened = Output::open(self.shared.clone(), &self.eq, self.device.as_deref(), want);
            if let (Err(e), Some(_)) = (&opened, want) {
                eprintln!("exclusive mode not possible: {e}");
                self.exclusive_error = Some(e.clone());
                opened = Output::open(self.shared.clone(), &self.eq, self.device.as_deref(), None);
            }
            self.apply_volume();
            match opened {
                Ok(out) => {
                    self.written = self.shared.consumed.load(Ordering::SeqCst);
                    let dop = out.exclusive.as_ref().is_some_and(|x| x.request.dop);
                    self.dop_monitor = dop.then(|| super::dsd::DopMonitor::new(out.sample_rate, out.channels));
                    self.spectrum = Some(Spectrum::new(if dop { super::dsd::DopMonitor::RATE } else { out.sample_rate }));
                    self.output = Some(out);
                }
                Err(err) => {
                    self.error = Some(err);
                    return false;
                }
            }
        }
        true
    }

    /// The device went away (e.g. headphones unplugged): reopen and continue where we were.
    fn recover_output(&mut self) {
        if !self.shared.failed.swap(false, Ordering::SeqCst) {
            return;
        }
        let position = self.position();
        self.output = None;
        if let Some(i) = self.current {
            self.start_at_keep(i, position, false, true);
        }
    }

    /// Another device was chosen: switch over where we are, playing or paused as before.
    fn reopen_output(&mut self) {
        if self.output.is_none() {
            return;
        }
        let position = self.position();
        let paused = self.status != Status::Playing;
        self.output = None;
        match self.current {
            Some(i) => self.start_at_keep(i, position, paused, true),
            None => self.publish(),
        }
    }

    fn open_source(&mut self, index: usize) -> Result<Source, String> {
        let out = self.output.as_ref().ok_or("no output")?;
        let track = &self.queue[index];
        let dop = out.exclusive.as_ref().is_some_and(|x| x.request.dop);
        Source::open(index, track, out.sample_rate, out.channels, gain_factor(&track.replay_gain, self.replay_gain), dop)
    }

    /// Starts playing `index` at `ms`, discarding everything buffered.
    fn start_at(&mut self, index: usize, ms: u64, paused: bool) {
        self.start_at_keep(index, ms, paused, false);
    }

    /// Like `start_at`; with `keep_listen` the play-count tracker continues (seek within a track).
    fn start_at_keep(&mut self, index: usize, ms: u64, paused: bool, keep_listen: bool) {
        self.error = None;
        self.resume_ms = None;
        self.pending_switch = None;
        if index >= self.queue.len() || !self.ensure_output(index) {
            self.status = Status::Stopped;
            self.publish();
            return;
        }
        let output = self.output.as_ref().expect("output");
        output.flush();
        self.written = self.shared.consumed.load(Ordering::SeqCst);
        self.pending.clear();
        self.held.clear();
        self.next_source = None;
        self.segments.clear();
        self.end_at = None;

        // Skip tracks that cannot be opened.
        let mut index = index;
        let source = loop {
            match self.open_source(index) {
                Ok(mut src) => {
                    let offset = if ms > 0 { src.decoder.seek(ms).unwrap_or(0) } else { 0 };
                    break Some((src, offset));
                }
                Err(err) => {
                    eprintln!("cannot play track: {err}");
                    self.error = Some(err);
                    if index + 1 >= self.queue.len() {
                        break None;
                    }
                    index += 1;
                }
            }
        };
        let Some((src, offset_ms)) = source else {
            self.source = None;
            self.status = Status::Stopped;
            self.publish();
            return;
        };

        self.source = Some(src);
        self.segments.push_back(Segment { at: self.written, index, offset_ms });
        self.current = Some(index);
        self.last_consumed = self.written;
        let track = &self.queue[index];
        if !(keep_listen && self.tracker.track_id() == Some(track.id)) {
            self.tracker.start(track.id, track.duration_ms, now());
            (self.emit)(PlayerEvent::Started { track_id: track.id });
        }
        self.preopen_next();
        self.set_paused(paused);
        self.fill();
    }

    fn preopen_next(&mut self) {
        let next = self.source.as_ref().map(|s| s.index + 1);
        self.next_source = next.filter(|&n| n < self.queue.len()).and_then(|n| self.open_source(n).ok());
    }

    fn enqueue(&mut self, tracks: Vec<PlayableTrack>) {
        let old_len = self.queue.len();
        self.queue.extend(tracks);
        self.queue_changed();
        if self.source.as_ref().is_some_and(|s| s.index + 1 == old_len) && self.next_source.is_none() {
            self.preopen_next();
        }
        // The queue had run out of tracks but is still playing its tail: continue seamlessly.
        if self.source.is_none()
            && self.end_at.is_some()
            && self.status == Status::Playing
            && old_len < self.queue.len()
            && self.pending_switch.is_none()
            && exclusive_request(&self.queue[old_len], self.exclusive, self.dop) == self.output_req
            && let Ok(src) = self.open_source(old_len)
        {
            self.source = Some(src);
            self.segments.push_back(Segment { at: self.written, index: old_len, offset_ms: 0 });
            self.end_at = None;
            self.preopen_next();
        }
        self.publish();
    }

    /// Publishes the queue's new content (the next state event carries the new revision).
    fn queue_changed(&mut self) {
        self.queue_rev += 1;
        if let Ok(mut q) = self.queue_snapshot.lock() {
            q.clone_from(&self.queue);
        }
    }

    fn set_paused(&mut self, paused: bool) {
        self.shared.paused.store(paused, Ordering::SeqCst);
        self.status = if paused { Status::Paused } else { Status::Playing };
        self.publish();
    }

    fn stop(&mut self) {
        if let Some(out) = &self.output {
            out.flush();
            self.written = self.shared.consumed.load(Ordering::SeqCst);
        }
        self.shared.paused.store(false, Ordering::SeqCst);
        self.resume_ms = None;
        self.pending_switch = None;
        self.source = None;
        self.next_source = None;
        self.pending.clear();
        self.held.clear();
        self.segments.clear();
        self.end_at = None;
        self.status = Status::Stopped;
        self.publish();
    }

    /// Decodes until the ring buffer is full.
    fn fill(&mut self) {
        let hold = self.crossfade_samples();
        let Some(output) = &mut self.output else { return };
        let channels = output.channels;
        loop {
            if !self.pending.is_empty() {
                let free = output.producer.slots();
                let n = self.pending.len().min(free - free % channels);
                if n == 0 {
                    return;
                }
                let (pushed, _) = output.producer.push_partial_slice(&self.pending[..n]);
                let pushed = pushed.len();
                self.pending.drain(..pushed);
                self.written += (pushed / channels) as u64;
                continue;
            }
            let Some(src) = &mut self.source else { return };
            if !src.done {
                if hold == 0 && self.held.is_empty() {
                    src.produce(&mut self.pending);
                } else {
                    // Keep the last `hold` samples back for a possible crossfade.
                    let mut chunk = Vec::new();
                    src.produce(&mut chunk);
                    self.held.extend(chunk);
                    let over = self.held.len().saturating_sub(hold);
                    let over = over - over % channels;
                    self.pending.extend(self.held.drain(..over));
                }
                continue;
            }
            // Track fully pushed: append the next one right behind it (gapless).
            let next_index = src.index + 1;
            // Exclusive mode and the next track needs another rate (or DoP/PCM): the device has
            // to be reopened (see below), no blend.
            let needs_switch = next_index < self.queue.len()
                && self.exclusive
                && exclusive_request(&self.queue[next_index], self.exclusive, self.dop) != self.output_req;
            let blend = next_index < self.queue.len()
                && !needs_switch
                && !self.held.is_empty()
                && crossfades(&self.queue[src.index], &self.queue[next_index], self.crossfade_ms);
            if !blend && !self.held.is_empty() {
                // No crossfade here: the held end plays as it is, right before the next track.
                self.pending.extend(self.held.drain(..));
                continue;
            }
            if next_index >= self.queue.len() {
                self.source = None;
                self.end_at = Some(self.written);
                return;
            }
            // Exclusive mode and the next track needs another rate (or DoP/PCM): the device has
            // to be reopened, so let this one play out and start the next afterwards.
            if needs_switch {
                self.source = None;
                self.end_at = Some(self.written);
                self.pending_switch = Some(next_index);
                return;
            }
            let dop = self.output_req.is_some_and(|r| r.dop);
            let next = match self.next_source.take().filter(|s| s.index == next_index) {
                Some(s) => Ok(s),
                None => Source::open(
                    next_index,
                    &self.queue[next_index],
                    output.sample_rate,
                    channels,
                    gain_factor(&self.queue[next_index].replay_gain, self.replay_gain),
                    dop,
                ),
            };
            match next {
                Ok(mut next) => {
                    // The next track becomes audible where its first samples go out: with a
                    // crossfade at the start of the blend.
                    self.segments.push_back(Segment { at: self.written, index: next_index, offset_ms: 0 });
                    if blend {
                        let tail: Vec<f32> = self.held.drain(..).collect();
                        let mut head = Vec::with_capacity(tail.len());
                        while head.len() < tail.len() && !next.done {
                            next.produce(&mut head);
                        }
                        self.pending.extend(crossfade_mix(&tail, &head, channels));
                        if head.len() > tail.len() {
                            self.pending.extend_from_slice(&head[tail.len()..]);
                        }
                    }
                    self.source = Some(next);
                    self.preopen_next();
                    return; // `output` borrow ends; the next loop run continues filling.
                }
                Err(err) => {
                    eprintln!("cannot play track: {err}");
                    // The held end plays unmixed.
                    self.pending.extend(self.held.drain(..));
                    // Pretend the broken track was played instantly and try the one after.
                    if let Some(s) = &mut self.source {
                        s.index = next_index;
                    }
                }
            }
        }
    }

    fn tick(&mut self) {
        let consumed = self.shared.consumed.load(Ordering::SeqCst);
        let rate = self.output.as_ref().map(|o| o.sample_rate).unwrap_or(44_100).max(1) as u64;
        let delta = consumed.saturating_sub(self.last_consumed);
        self.last_consumed = consumed;

        if let Some(seg) = advance_segments(&mut self.segments, consumed)
            && self.current != Some(seg.index)
        {
            // Gapless switch to the next track: the frames since its start belong to it.
            self.current = Some(seg.index);
            let track = &self.queue[seg.index];
            self.tracker.start(track.id, track.duration_ms, now());
            (self.emit)(PlayerEvent::Started { track_id: track.id });
            let into_new = consumed.saturating_sub(seg.at);
            if let Some(id) = self.tracker.listened(into_new * 1000 / rate) {
                (self.emit)(PlayerEvent::Played { track_id: id, at: self.tracker.started_at });
            }
            self.publish();
        } else if let Some(id) = self.tracker.listened(delta * 1000 / rate) {
            (self.emit)(PlayerEvent::Played { track_id: id, at: self.tracker.started_at });
        }
        if self.end_at.is_some_and(|end| consumed >= end) {
            self.end_at = None;
            if let Some(next) = self.pending_switch.take() {
                self.start_at(next, 0, false);
                return;
            }
            self.status = Status::Stopped;
            self.segments.clear();
            self.publish();
            return;
        }
        if self.last_position.elapsed() >= POSITION_INTERVAL {
            self.last_position = Instant::now();
            let position = self.position();
            // Keeps `Player::state` current, e.g. for saving the session on exit.
            if let Ok(mut snap) = self.snapshot.lock() {
                snap.position_ms = position;
            }
            (self.emit)(PlayerEvent::Position(position));
        }
        self.tick_spectrum();
    }

    /// Reads what the device played since the last call and, if wanted, sends a spectrum frame.
    fn tick_spectrum(&mut self) {
        let Some(out) = &mut self.output else { return };
        let mut n = out.tap.slots();
        if self.dop_monitor.is_some() {
            // The callback may be in the middle of a frame.
            n -= n % out.channels;
        }
        self.tap_buf.clear();
        if let Ok(chunk) = out.tap.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            self.tap_buf.extend_from_slice(a);
            self.tap_buf.extend_from_slice(b);
            chunk.commit_all();
        }
        let Some(spectrum) = &mut self.spectrum else { return };
        if !self.spectrum_on {
            return;
        }
        match &mut self.dop_monitor {
            Some(monitor) => {
                let mut mono = Vec::new();
                monitor.push(&self.tap_buf, &mut mono);
                spectrum.push(&mono);
            }
            None => spectrum.push(&self.tap_buf),
        }
        if self.last_spectrum.elapsed() >= SPECTRUM_INTERVAL {
            self.last_spectrum = Instant::now();
            (self.emit)(PlayerEvent::Spectrum(spectrum.frame()));
        }
    }

    fn position(&self) -> u64 {
        let (Some(seg), Some(out)) = (self.segments.front(), &self.output) else { return self.resume_ms.unwrap_or(0) };
        let consumed = self.shared.consumed.load(Ordering::SeqCst);
        position_ms(seg, consumed, out.sample_rate)
    }

    fn signal_path(&self) -> Option<SignalPath> {
        let out = self.output.as_ref()?;
        let track = self.current.and_then(|i| self.queue.get(i))?;
        let dop = out.exclusive.as_ref().is_some_and(|x| x.request.dop);
        let is_dsd = matches!(track.format.as_str(), "DSF" | "DFF");
        // DoP passes DSD through: no conversion, no gain, no EQ, no volume.
        let gain = if dop { 1.0 } else { gain_factor(&track.replay_gain, self.replay_gain) };
        let dsd_pcm = (is_dsd && !dop).then(|| super::dsd::pcm_rate(track.sample_rate.unwrap_or(super::dsd::DSD64)));
        let resampled = !dop && dsd_pcm.or(track.sample_rate).is_some_and(|r| r != out.sample_rate);
        let replay_gain_db = (gain != 1.0).then(|| 20.0 * gain.log10());
        let replay_gain_measured = replay_gain_db.is_some() && pick(&track.replay_gain, self.replay_gain).is_some_and(|p| p.2);
        let eq = self.eq.is_active() && !dop;
        let attenuated = self.volume < 1.0 && !self.volume_fixed();
        let exclusive = out.exclusive.is_some();
        Some(SignalPath {
            format: track.format.clone(),
            source_rate: track.sample_rate,
            source_bits: track.bit_depth,
            dsd_pcm_rate: dsd_pcm,
            resampled,
            replay_gain_db,
            replay_gain_measured,
            eq,
            attenuated,
            device: out.device.clone(),
            output_rate: out.sample_rate,
            output_channels: out.channels,
            output_format: out.format.clone(),
            exclusive,
            dop,
            bit_perfect: exclusive && (dop || (dsd_pcm.is_none() && !resampled && replay_gain_db.is_none() && !eq && !attenuated)),
            exclusive_error: self.exclusive_error.clone(),
        })
    }

    fn publish(&mut self) {
        let track = self.current.and_then(|i| self.queue.get(i)).cloned();
        let state = PlayerState {
            status: self.status,
            duration_ms: track.as_ref().map(|t| t.duration_ms).unwrap_or(0),
            track,
            index: self.current,
            queue_len: self.queue.len(),
            queue_rev: self.queue_rev,
            position_ms: self.position(),
            volume: self.volume,
            replay_gain: self.replay_gain.mode,
            replay_gain_prefer_measured: self.replay_gain.prefer_measured,
            error: self.error.clone(),
            signal: self.signal_path(),
            volume_fixed: self.volume_fixed(),
        };
        if let Ok(mut snap) = self.snapshot.lock() {
            *snap = state.clone();
        }
        (self.emit)(PlayerEvent::State(Box::new(state)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_follow_consumed_frames() {
        let mut segs = VecDeque::from([
            Segment { at: 0, index: 0, offset_ms: 0 },
            Segment { at: 44_100, index: 1, offset_ms: 0 },
        ]);
        let seg = advance_segments(&mut segs, 22_050).unwrap();
        assert_eq!((seg.index, position_ms(&seg, 22_050, 44_100)), (0, 500));
        let seg = advance_segments(&mut segs, 44_100).unwrap();
        assert_eq!((seg.index, position_ms(&seg, 44_100, 44_100)), (1, 0));
        assert_eq!(segs.len(), 1);
    }

    #[test]
    fn position_includes_seek_offset() {
        let seg = Segment { at: 1000, index: 3, offset_ms: 60_000 };
        assert_eq!(position_ms(&seg, 1000 + 48_000, 48_000), 61_000);
        // Before the segment starts (frames still buffered from before) it reads its offset.
        assert_eq!(position_ms(&seg, 500, 48_000), 60_000);
    }

    #[test]
    fn crossfade_keeps_length_and_fades_across() {
        let tail = vec![1.0; 8]; // 4 stereo frames
        let head = vec![1.0; 6]; // shorter: padded with silence
        let mixed = crossfade_mix(&tail, &head, 2);
        assert_eq!(mixed.len(), 8);
        // Starts mostly with the old track, ends mostly with the new one; equal power keeps it near 1.
        assert!(mixed[0] > 1.0 && mixed[0] < 1.42);
        assert!(mixed[6] < 0.2, "last frame has no head left: only the faded-out tail");
        let only_tail = crossfade_mix(&[1.0, 1.0, 1.0, 1.0], &[], 1);
        assert!(only_tail[0] > only_tail[3]);
    }

    #[test]
    fn crossfade_only_between_albums() {
        let t = |album: Option<i64>| PlayableTrack {
            id: 1,
            path: String::new(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            album_id: album,
            duration_ms: 0,
            format: String::new(),
            sample_rate: None,
            bit_depth: None,
            cover: None,
            explicit: false,
            automix: false,
            live: false,
            replay_gain: Default::default(),
            fallback: None,
        };
        assert!(!crossfades(&t(Some(1)), &t(Some(1)), 5000));
        assert!(crossfades(&t(Some(1)), &t(Some(2)), 5000));
        assert!(crossfades(&t(None), &t(None), 5000));
        assert!(!crossfades(&t(Some(1)), &t(Some(2)), 0));
    }

    #[test]
    fn volume_curve_bounds() {
        assert_eq!(volume_curve(0.0), 0.0);
        assert_eq!(volume_curve(1.0), 1.0);
        assert_eq!(volume_curve(0.5), 0.25);
        assert_eq!(volume_curve(2.0), 1.0);
    }
}
