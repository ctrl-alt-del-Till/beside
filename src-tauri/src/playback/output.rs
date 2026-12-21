//! Audio output through cpal. The engine thread pushes samples into a lock-free ring buffer;
//! the device callback pulls them, applies equalizer and volume and counts consumed frames.

use super::eq::{EqParams, EqProcessor, EqSettings};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// State shared between the engine thread and the device callback.
#[derive(Default)]
pub struct Shared {
    pub paused: AtomicBool,
    /// Volume as f32 bits (0.0–1.0, already curved).
    volume: AtomicU32,
    /// Frames taken out of the ring buffer (played or flushed).
    pub consumed: AtomicU64,
    flush_requested: AtomicU64,
    flush_done: AtomicU64,
    /// Set by the error callback, e.g. when the device disappears.
    pub failed: AtomicBool,
}

impl Shared {
    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.to_bits(), Ordering::Relaxed);
    }
    fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }
}

/// What the exclusive output was asked for: the track's own format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExclusiveRequest {
    pub rate: u32,
    pub channels: usize,
    /// DSD over PCM: needs 24 valid bits and no processing at all.
    pub dop: bool,
}

/// An open exclusive stream: what was asked for and the device format it got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExclusiveInfo {
    pub request: ExclusiveRequest,
    pub format: String,
}

enum Backend {
    Cpal(#[allow(dead_code)] Stream),
    #[cfg(windows)]
    Wasapi(#[allow(dead_code)] super::output_wasapi::ExclusiveStream),
    /// Stream first: fields drop in order, so the device is given back after the stream stopped.
    #[cfg(target_os = "macos")]
    CoreAudio(#[allow(dead_code)] Stream, #[allow(dead_code)] super::output_coreaudio::HogGuard),
}

pub struct Output {
    _backend: Backend,
    /// Some while the device is used exclusively.
    pub exclusive: Option<ExclusiveInfo>,
    pub producer: Producer<f32>,
    pub shared: Arc<Shared>,
    pub sample_rate: u32,
    pub channels: usize,
    /// Device name as the system shows it.
    pub device: String,
    /// Sample format the device takes ("F32", "I16", …).
    pub format: String,
    /// Mono copy of what the device plays (after the equalizer, before volume), for the spectrum
    /// analyser. With DoP: the untouched words of all channels, interleaved (see `dsd::DopMonitor`).
    pub tap: Consumer<f32>,
    /// New equalizer parameters for the callback.
    eq_tx: Producer<EqParams>,
}

impl Output {
    /// Opens the chosen output device (`device_id` from `list_devices`), or the system default
    /// if none is chosen or it is not there (unplugged). Shared mode uses the device's default
    /// format; with `exclusive` the device is taken over at the track's format (Windows, macOS).
    pub fn open(shared: Arc<Shared>, eq: &EqSettings, device_id: Option<&str>, exclusive: Option<ExclusiveRequest>) -> Result<Self, String> {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(req) = exclusive {
            return Self::open_exclusive(shared, eq, device_id, req);
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = exclusive;
        let device = find_device(device_id)?;
        let device_name = device.to_string();
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.config();
        let sample_rate = config.sample_rate;
        let channels = config.channels as usize;

        // About half a second of buffer: enough against hiccups, flushed on seek anyway.
        let (producer, consumer) = RingBuffer::<f32>::new((sample_rate as usize / 2) * channels);
        // A quarter second; when nobody reads it, the newest samples are simply dropped.
        let (tap_producer, tap) = RingBuffer::<f32>::new(sample_rate as usize / 4);
        let (eq_tx, eq_rx) = RingBuffer::<EqParams>::new(16);
        let cb = Callback { consumer, tap: tap_producer, tap_words: false, eq_rx, eq: EqProcessor::new(EqParams::new(eq, sample_rate)), shared: shared.clone() };
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, cb),
            SampleFormat::I16 => build::<i16>(&device, config, cb),
            SampleFormat::I32 => build::<i32>(&device, config, cb),
            SampleFormat::U16 => build::<u16>(&device, config, cb),
            other => return Err(crate::errors::err("playback.unsupported_format", other)),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            _backend: Backend::Cpal(stream),
            exclusive: None,
            producer,
            shared,
            sample_rate,
            channels,
            device: device_name,
            format: format!("{format:?}").to_uppercase(),
            tap,
            eq_tx,
        })
    }

    #[cfg(windows)]
    fn open_exclusive(shared: Arc<Shared>, eq: &EqSettings, device_id: Option<&str>, req: ExclusiveRequest) -> Result<Self, String> {
        let (sample_rate, channels) = (req.rate, req.channels);
        let (producer, consumer) = RingBuffer::<f32>::new((sample_rate as usize / 2) * channels);
        let (tap_producer, tap) = RingBuffer::<f32>::new(sample_rate as usize / 4 * if req.dop { channels } else { 1 });
        let (eq_tx, eq_rx) = RingBuffer::<EqParams>::new(16);
        // DoP data must reach the device untouched: no equalizer, whatever is set.
        let params = if req.dop { EqParams::OFF } else { EqParams::new(eq, sample_rate) };
        let cb = Callback { consumer, tap: tap_producer, tap_words: req.dop, eq_rx, eq: EqProcessor::new(params), shared: shared.clone() };
        let (stream, device, format) = super::output_wasapi::open(device_id, sample_rate, channels, req.dop, cb)?;
        Ok(Self {
            _backend: Backend::Wasapi(stream),
            exclusive: Some(ExclusiveInfo { request: req, format: format.label() }),
            producer,
            shared,
            sample_rate,
            channels,
            device,
            format: format.label(),
            tap,
            eq_tx,
        })
    }

    #[cfg(target_os = "macos")]
    fn open_exclusive(shared: Arc<Shared>, eq: &EqSettings, device_id: Option<&str>, req: ExclusiveRequest) -> Result<Self, String> {
        let (sample_rate, channels) = (req.rate, req.channels);
        let device = find_device(device_id)?;
        let device_name = device.to_string();
        let (hog, format) = super::output_coreaudio::prepare(&device_name, sample_rate, channels, req.dop)?;
        let (producer, consumer) = RingBuffer::<f32>::new((sample_rate as usize / 2) * channels);
        let (tap_producer, tap) = RingBuffer::<f32>::new(sample_rate as usize / 4 * if req.dop { channels } else { 1 });
        let (eq_tx, eq_rx) = RingBuffer::<EqParams>::new(16);
        let params = if req.dop { EqParams::OFF } else { EqParams::new(eq, sample_rate) };
        let cb = Callback { consumer, tap: tap_producer, tap_words: req.dop, eq_rx, eq: EqProcessor::new(params), shared: shared.clone() };
        // I32 carries 16/24-bit samples and DoP words exactly; CoreAudio drops only zero bits on
        // the way to a 24-bit device.
        let config = StreamConfig { channels: channels as u16, sample_rate, buffer_size: cpal::BufferSize::Default };
        let stream = build::<i32>(&device, config, cb)?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            _backend: Backend::CoreAudio(stream, hog),
            exclusive: Some(ExclusiveInfo { request: req, format: format.to_string() }),
            producer,
            shared,
            sample_rate,
            channels,
            device: device_name,
            format: format.to_string(),
            tap,
            eq_tx,
        })
    }

    /// New equalizer settings; heard with the next callback. Ignored for DoP.
    pub fn set_eq(&mut self, eq: &EqSettings) {
        if self.exclusive.as_ref().is_some_and(|x| x.request.dop) {
            return;
        }
        let _ = self.eq_tx.push(EqParams::new(eq, self.sample_rate));
    }

    /// Drops everything buffered but not yet played. Blocks briefly until the callback did it.
    pub fn flush(&self) {
        let id = self.shared.flush_requested.fetch_add(1, Ordering::SeqCst) + 1;
        for _ in 0..200 {
            if self.shared.flush_done.load(Ordering::SeqCst) >= id || self.shared.failed.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// The chosen device (`device_id` from `list_devices`), or the system default if none is chosen
/// or it is not there (unplugged).
fn find_device(device_id: Option<&str>) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    let chosen = device_id.and_then(|id| host.output_devices().ok()?.find(|d| d.id().is_ok_and(|d_id| d_id.to_string() == id)));
    match chosen {
        Some(d) => Ok(d),
        None => host.default_output_device().ok_or_else(|| crate::errors::err0("playback.no_device")),
    }
}

/// Name of the device that `device_id` opens (the system default if it is not there).
pub fn device_name(device_id: Option<&str>) -> Option<String> {
    find_device(device_id).ok().map(|d| d.to_string())
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

/// Output devices of the system and the name of the default one.
pub fn list_devices() -> (Vec<DeviceInfo>, Option<String>) {
    let host = cpal::default_host();
    let default = host.default_output_device().map(|d| d.to_string());
    let devices = host
        .output_devices()
        .map(|it| it.filter_map(|d| Some(DeviceInfo { id: d.id().ok()?.to_string(), name: d.to_string() })).collect())
        .unwrap_or_default();
    (devices, default)
}

/// Everything the device callback owns.
pub(super) struct Callback {
    consumer: Consumer<f32>,
    tap: Producer<f32>,
    /// DoP: tap every word instead of a mono mix (mixing would destroy the bits).
    tap_words: bool,
    eq_rx: Consumer<EqParams>,
    eq: EqProcessor,
    pub(super) shared: Arc<Shared>,
}

fn build<T>(device: &cpal::Device, config: StreamConfig, mut cb: Callback) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let err_shared = cb.shared.clone();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| fill(data, channels, &mut cb),
            move |err| {
                eprintln!("audio output error: {err}");
                err_shared.failed.store(true, Ordering::SeqCst);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// Device callback: must not block or allocate.
pub(super) fn fill<T: SizedSample + FromSample<f32>>(data: &mut [T], channels: usize, cb: &mut Callback) {
    let Callback { consumer, tap, tap_words, eq_rx, eq, shared } = cb;
    while let Ok(params) = eq_rx.pop() {
        eq.set(params);
    }
    let requested = shared.flush_requested.load(Ordering::SeqCst);
    if shared.flush_done.load(Ordering::SeqCst) < requested {
        let n = consumer.slots();
        if let Ok(chunk) = consumer.read_chunk(n) {
            chunk.commit_all();
        }
        shared.consumed.fetch_add((n / channels) as u64, Ordering::SeqCst);
        shared.flush_done.store(requested, Ordering::SeqCst);
    }

    let silence = T::from_sample(0.0f32);
    if shared.paused.load(Ordering::Relaxed) {
        data.fill(silence);
        return;
    }

    let available = consumer.slots();
    let n = data.len().min(available - available % channels);
    let volume = shared.volume();
    if let Ok(chunk) = consumer.read_chunk(n) {
        let (a, b) = chunk.as_slices();
        let (mut sum, mut k) = (0.0f32, 0);
        let eq_on = eq.active();
        for (dst, &src) in data.iter_mut().zip(a.iter().chain(b)) {
            let src = if eq_on { eq.process(k, src) } else { src };
            *dst = T::from_sample(src * volume);
            sum += src;
            k += 1;
            if k == channels {
                if !*tap_words {
                    let _ = tap.push(sum / channels as f32);
                }
                (sum, k) = (0.0, 0);
            }
        }
        if *tap_words {
            // Whole frames only, so the channels never get out of step.
            let fits = tap.slots() - tap.slots() % channels;
            for &word in a.iter().chain(b).take(fits) {
                let _ = tap.push(word);
            }
        }
        chunk.commit_all();
    }
    data[n..].fill(silence);
    shared.consumed.fetch_add((n / channels) as u64, Ordering::SeqCst);
}
