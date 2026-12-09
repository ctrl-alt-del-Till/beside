//! Audio output through cpal. The engine thread pushes samples into a lock-free ring buffer;
//! the device callback pulls them, applies volume and counts consumed frames.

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

pub struct Output {
    _stream: Stream,
    pub producer: Producer<f32>,
    pub shared: Arc<Shared>,
    pub sample_rate: u32,
    pub channels: usize,
    /// Mono copy of what the device plays (before volume), for the spectrum analyser.
    pub tap: Consumer<f32>,
}

impl Output {
    /// Opens the default output device with its default format.
    pub fn open(shared: Arc<Shared>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or_else(|| crate::errors::err0("playback.no_device"))?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.config();
        let sample_rate = config.sample_rate;
        let channels = config.channels as usize;

        // About half a second of buffer: enough against hiccups, flushed on seek anyway.
        let (producer, consumer) = RingBuffer::<f32>::new((sample_rate as usize / 2) * channels);
        // A quarter second; when nobody reads it, the newest samples are simply dropped.
        let (tap_producer, tap) = RingBuffer::<f32>::new(sample_rate as usize / 4);
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, consumer, tap_producer, shared.clone()),
            SampleFormat::I16 => build::<i16>(&device, config, consumer, tap_producer, shared.clone()),
            SampleFormat::I32 => build::<i32>(&device, config, consumer, tap_producer, shared.clone()),
            SampleFormat::U16 => build::<u16>(&device, config, consumer, tap_producer, shared.clone()),
            other => return Err(crate::errors::err("playback.unsupported_format", other)),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { _stream: stream, producer, shared, sample_rate, channels, tap })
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

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut consumer: Consumer<f32>,
    mut tap: Producer<f32>,
    shared: Arc<Shared>,
) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let err_shared = shared.clone();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| fill(data, channels, &mut consumer, &mut tap, &shared),
            move |err| {
                eprintln!("audio output error: {err}");
                err_shared.failed.store(true, Ordering::SeqCst);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// Device callback: must not block or allocate.
fn fill<T: SizedSample + FromSample<f32>>(
    data: &mut [T],
    channels: usize,
    consumer: &mut Consumer<f32>,
    tap: &mut Producer<f32>,
    shared: &Shared,
) {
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
        for (dst, src) in data.iter_mut().zip(a.iter().chain(b)) {
            *dst = T::from_sample(src * volume);
            sum += src;
            k += 1;
            if k == channels {
                let _ = tap.push(sum / channels as f32);
                (sum, k) = (0.0, 0);
            }
        }
        chunk.commit_all();
    }
    data[n..].fill(silence);
    shared.consumed.fetch_add((n / channels) as u64, Ordering::SeqCst);
}
