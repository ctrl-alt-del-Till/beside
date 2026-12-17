//! Sound quality check, in the background and only when asked for:
//! - Dynamic range (DR) per track, as the well-known DR meter computes it.
//! - Authenticity of lossless files: a steep cut in the spectrum below 20 kHz points to a lossy
//!   source (MP3/AAC converted to FLAC), one around 22–24 kHz in a high-rate file to upsampling
//!   from CD/DAT rates; 24-bit files whose lowest 8 bits are always empty are padded 16-bit.
//!
//! Results go into `tracks.quality_*` and `tracks.dr`; the scanner clears them when the file changes.

use crate::util::now;
use super::Library;
use crate::db;
use crate::errors::err0;
use crate::playback::decoder::TrackDecoder;
use rayon::prelude::*;
use rusqlite::{Connection, ToSql, params};
use rustfft::{FftPlanner, num_complex::Complex};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, State};

pub const EVENT_PROGRESS: &str = "library://quality-progress";
pub const EVENT_FINISHED: &str = "library://quality-finished";

/// DR meter block length.
const DR_BLOCK_SECS: f64 = 3.0;
/// FFT size for the averaged spectrum and the spectrogram.
const FFT: usize = 4096;
/// Every n-th FFT window is used for the averaged spectrum (plenty for an average, much faster).
const SPECTRUM_STRIDE: usize = 6;
/// A drop of this many dB within about 1 kHz counts as a hard cut (encoders cut like a wall,
/// natural recordings roll off slowly).
const CUT_DROP_DB: f32 = 25.0;

#[derive(Default)]
pub struct QualityState {
    running: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// Nothing suspicious.
    Ok,
    /// Lossless file with a hard cut below 20 kHz: probably made from MP3/AAC.
    Lossy,
    /// High sample rate, but nothing above 22–24 kHz: probably upsampled from 44.1/48 kHz.
    Upsampled,
    /// 24 bit, but only 16 bit used.
    Padded,
    /// Lossy format: nothing to check (only DR and the bandwidth are measured).
    NotApplicable,
}

impl Verdict {
    fn as_str(self) -> &'static str {
        match self {
            Verdict::Ok => "ok",
            Verdict::Lossy => "lossy",
            Verdict::Upsampled => "upsampled",
            Verdict::Padded => "padded",
            Verdict::NotApplicable => "na",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub dr: Option<u8>,
    /// Frequency of a hard cut in Hz, None if the spectrum reaches (nearly) Nyquist or rolls off naturally.
    pub cutoff_hz: Option<u32>,
    /// Some(16) for 24-bit files that only use 16 bit.
    pub effective_bits: Option<u8>,
    pub verdict: Verdict,
}

// ---------- DR ----------

/// DR meter per channel: blocks of 3 s; RMS of the loudest 20 % of blocks against the
/// second-highest block peak. Returns the rounded mean over the channels.
#[derive(Default)]
pub struct DrMeter {
    block_len: usize,
    /// Per channel: (sum of squares, peak) of the running block, and finished blocks (rms, peak).
    running: Vec<(f64, f32)>,
    blocks: Vec<Vec<(f64, f32)>>,
    filled: usize,
}

impl DrMeter {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        Self {
            block_len: (sample_rate as f64 * DR_BLOCK_SECS) as usize,
            running: vec![(0.0, 0.0); channels],
            blocks: vec![Vec::new(); channels],
            filled: 0,
        }
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        let ch = self.running.len();
        for frame in interleaved.chunks_exact(ch) {
            for (c, &x) in frame.iter().enumerate() {
                let r = &mut self.running[c];
                r.0 += (x as f64) * (x as f64);
                r.1 = r.1.max(x.abs());
            }
            self.filled += 1;
            if self.filled == self.block_len {
                self.close_block();
            }
        }
    }

    fn close_block(&mut self) {
        let n = self.filled.max(1) as f64;
        for (c, r) in self.running.iter_mut().enumerate() {
            // The DR meter's RMS has a factor 2: a full-scale sine reads 0 dB.
            self.blocks[c].push(((2.0 * r.0 / n).sqrt(), r.1));
            *r = (0.0, 0.0);
        }
        self.filled = 0;
    }

    pub fn finish(mut self) -> Option<u8> {
        // A last partial block counts if it has at least a second.
        if self.filled * 3 >= self.block_len {
            self.close_block();
        }
        let mut sum = 0.0;
        let mut channels = 0;
        for blocks in &self.blocks {
            if blocks.len() < 2 {
                continue;
            }
            let mut rms: Vec<f64> = blocks.iter().map(|b| b.0).collect();
            rms.sort_by(|a, b| b.total_cmp(a));
            let top = ((rms.len() as f64 * 0.2).round() as usize).max(1);
            let rms_top = (rms[..top].iter().map(|r| r * r).sum::<f64>() / top as f64).sqrt();
            let mut peaks: Vec<f32> = blocks.iter().map(|b| b.1).collect();
            peaks.sort_by(|a, b| b.total_cmp(a));
            let peak2 = peaks[1] as f64;
            if rms_top <= 1e-9 || peak2 <= 1e-9 {
                continue;
            }
            sum += 20.0 * (peak2 / rms_top).log10();
            channels += 1;
        }
        (channels > 0).then(|| (sum / channels as f64).round().clamp(0.0, 40.0) as u8)
    }
}

// ---------- Spectrum ----------

fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos()).collect()
}

/// Running average power spectrum of a mono signal.
pub struct SpectrumAverage {
    window: Vec<f32>,
    buf: Vec<f32>,
    power: Vec<f64>,
    frames: usize,
    seen: usize,
    fft: Arc<dyn rustfft::Fft<f32>>,
    scratch: Vec<Complex<f32>>,
}

impl SpectrumAverage {
    pub fn new() -> Self {
        Self {
            window: hann(FFT),
            buf: Vec::with_capacity(FFT),
            power: vec![0.0; FFT / 2],
            frames: 0,
            seen: 0,
            fft: FftPlanner::new().plan_fft_forward(FFT),
            scratch: vec![Complex::default(); FFT],
        }
    }

    pub fn push(&mut self, mono: &[f32]) {
        for &x in mono {
            self.buf.push(x);
            if self.buf.len() == FFT {
                self.seen += 1;
                if self.seen.is_multiple_of(SPECTRUM_STRIDE) {
                    for (s, (&v, &w)) in self.scratch.iter_mut().zip(self.buf.iter().zip(&self.window)) {
                        *s = Complex::new(v * w, 0.0);
                    }
                    self.fft.process(&mut self.scratch);
                    for (p, c) in self.power.iter_mut().zip(&self.scratch) {
                        *p += c.norm_sqr() as f64;
                    }
                    self.frames += 1;
                }
                self.buf.clear();
            }
        }
    }

    /// Level per bin in dB (bin i is at i × rate / FFT Hz).
    pub fn db(&self) -> Vec<f32> {
        let n = self.frames.max(1) as f64;
        self.power.iter().map(|p| (10.0 * (p / n + 1e-20).log10()) as f32).collect()
    }
}

/// Frequency of a hard cut, if any: the highest frequency where the level falls by
/// `CUT_DROP_DB` within about 1 kHz and stays down up to the top.
pub fn find_cutoff(db: &[f32], sample_rate: u32) -> Option<u32> {
    let hz_per_bin = sample_rate as f32 / FFT as f32;
    let nyquist = sample_rate as f32 / 2.0;
    // Smooth over ~200 Hz, in power (averaging dB would let gaps between partials dominate).
    let r = ((100.0 / hz_per_bin).round() as usize).max(1);
    let power: Vec<f64> = db.iter().map(|&d| 10f64.powf(d as f64 / 10.0)).collect();
    let smooth: Vec<f32> = (0..db.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(r), (i + r + 1).min(db.len()));
            (10.0 * (power[a..b].iter().sum::<f64>() / (b - a) as f64 + 1e-20).log10()) as f32
        })
        .collect();
    let w = ((500.0 / hz_per_bin).round() as usize).max(1);
    let lo = (5_000.0 / hz_per_bin) as usize;
    let top = smooth.len().saturating_sub(w);
    let mean = |a: usize, b: usize| smooth[a..b].iter().sum::<f32>() / (b - a).max(1) as f32;
    // Scan downwards: the first (highest) wall wins.
    for i in (lo.max(w)..top).rev() {
        let below = mean(i - w, i);
        let above = mean(i, i + w);
        if below - above >= CUT_DROP_DB {
            // Everything above must stay near the floor (no music above the "cut").
            let rest = mean(i, smooth.len());
            if below - rest >= CUT_DROP_DB {
                let hz = i as f32 * hz_per_bin;
                // A cut right at Nyquist is just the anti-alias filter.
                return (hz < nyquist * 0.94).then_some(hz.round() as u32);
            }
        }
    }
    None
}

pub fn verdict(format: &str, sample_rate: u32, bits: Option<u8>, cutoff: Option<u32>, effective_bits: Option<u8>) -> Verdict {
    if !matches!(format, "FLAC" | "ALAC" | "WAV" | "DSF" | "DFF") {
        return Verdict::NotApplicable;
    }
    match cutoff {
        Some(hz) if hz < 20_500 => return Verdict::Lossy,
        Some(hz) if sample_rate > 48_000 && hz <= 24_500 => return Verdict::Upsampled,
        _ => {}
    }
    if bits.is_some_and(|b| b > 16) && effective_bits == Some(16) {
        return Verdict::Padded;
    }
    Verdict::Ok
}

/// Decodes the whole file once and measures everything.
pub fn measure(path: &Path, format: &str, bits: Option<u8>, cancel: &AtomicBool) -> Result<Measured, String> {
    let mut dec = TrackDecoder::open(path)?;
    let (rate, ch) = (dec.sample_rate, dec.channels.max(1));
    let mut dr = DrMeter::new(rate, ch);
    let mut spectrum = SpectrumAverage::new();
    let check_bits = bits.is_some_and(|b| b > 16);
    let mut uses_low_bits = false;
    let (mut chunk, mut mono) = (Vec::new(), Vec::new());
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        chunk.clear();
        if !dec.next_chunk(&mut chunk)? {
            break;
        }
        dr.push(&chunk);
        if check_bits && !uses_low_bits {
            // 16-bit values padded to 24 bit decode to exact multiples of 1/32768.
            uses_low_bits = chunk.iter().any(|&x| (x * 32_768.0).fract() != 0.0);
        }
        mono.clear();
        mono.extend(chunk.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
        spectrum.push(&mono);
    }
    let cutoff = find_cutoff(&spectrum.db(), rate);
    let effective_bits = (check_bits && !uses_low_bits).then_some(16);
    Ok(Measured { dr: dr.finish(), cutoff_hz: cutoff, effective_bits, verdict: verdict(format, rate, bits, cutoff, effective_bits) })
}

// ---------- Spectrogram ----------

/// Spectrogram of the whole track for the detail view: `cols` time slices × `rows` frequency bands
/// (0 Hz at the bottom row), levels 0–255 for −120…0 dB. Binary layout for the frontend:
/// u16 cols, u16 rows, u32 sample rate (little endian), then rows × cols bytes, row by row from the top.
pub fn spectrogram(path: &Path, duration_ms: u64, cols: usize, rows: usize) -> Result<Vec<u8>, String> {
    let mut dec = TrackDecoder::open(path)?;
    let (rate, ch) = (dec.sample_rate, dec.channels.max(1));
    let size = 2048;
    let hop = size / 2;
    // Streamed (a long hi-res track would not fit in memory): columns follow the expected length.
    let expected = ((duration_ms as f64 / 1000.0 * rate as f64) as usize).max(size);
    let windows = expected.saturating_sub(size) / hop + 1;
    // At most ~8 windows per column: enough detail, bounded time for long tracks.
    let step = (windows / (cols * 8)).max(1);
    let window = hann(size);
    let fft = FftPlanner::new().plan_fft_forward(size);
    let mut buf = vec![Complex::default(); size];
    let mut grid = vec![0f64; cols * rows];
    let mut counts = vec![0u32; cols];
    let bins_per_row = (size / 2) as f64 / rows as f64;
    let mut add = |samples: &mut dyn Iterator<Item = f32>, w: usize| {
        for (b, (x, &h)) in buf.iter_mut().zip(samples.zip(&window)) {
            *b = Complex::new(x * h, 0.0);
        }
        fft.process(&mut buf);
        let col = (w * cols / windows).min(cols - 1);
        counts[col] += 1;
        for row in 0..rows {
            let (a, b) = ((row as f64 * bins_per_row) as usize, (((row + 1) as f64 * bins_per_row) as usize).max(1));
            let p = buf[a..b.min(size / 2)].iter().map(|c| c.norm_sqr() as f64).fold(0.0, f64::max);
            grid[row * cols + col] += p;
        }
    };
    let mut ring: std::collections::VecDeque<f32> = std::collections::VecDeque::with_capacity(size + 8192);
    let mut chunk = Vec::new();
    // DSD files are huge (gigabytes) and slow to convert, but cheap to seek in: for long local ones
    // read only two windows per column (each jump costs a disk seek on hard drives).
    let jump = windows / (cols * 2);
    let seeking = jump >= 4 && crate::playback::dsd::is_dsd_path(path) && !crate::navidrome::is_remote(&path.to_string_lossy());
    if seeking {
        // The converter's filters need a moment after each jump.
        const SETTLE: usize = 256;
        for w in (0..windows).step_by(jump) {
            dec.seek((w * hop) as u64 * 1000 / rate as u64)?;
            ring.clear();
            while ring.len() < SETTLE + size {
                chunk.clear();
                if !dec.next_chunk(&mut chunk)? {
                    break;
                }
                ring.extend(chunk.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
            }
            if ring.len() >= SETTLE + size {
                add(&mut ring.iter().skip(SETTLE).copied(), w);
            }
        }
    }
    if !seeking {
        let mut w = 0usize;
        loop {
            chunk.clear();
            if !dec.next_chunk(&mut chunk)? {
                break;
            }
            ring.extend(chunk.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
            while ring.len() >= size {
                if w.is_multiple_of(step) {
                    add(&mut ring.iter().copied(), w);
                }
                ring.drain(..hop);
                w += 1;
            }
        }
    }
    // Full-scale sine in a Hann window of `size`: amplitude size/4 → power (size/4)².
    let reference = (size as f64 / 4.0).powi(2);
    let mut out = Vec::with_capacity(8 + cols * rows);
    out.extend_from_slice(&(cols as u16).to_le_bytes());
    out.extend_from_slice(&(rows as u16).to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    for row in (0..rows).rev() {
        for col in 0..cols {
            let n = counts[col].max(1) as f64;
            let db = 10.0 * (grid[row * cols + col] / n / reference + 1e-20).log10();
            out.push((((db + 120.0) / 120.0).clamp(0.0, 1.0) * 255.0) as u8);
        }
    }
    Ok(out)
}

// ---------- Job ----------

struct Candidate {
    id: i64,
    path: PathBuf,
    format: String,
    bits: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityProgress {
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QualitySummary {
    pub done: usize,
    pub total: usize,
    /// Lossless files with a suspicious result.
    pub suspicious: usize,
    pub failed: usize,
    pub cancelled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityStatus {
    pub running: bool,
    /// Tracks not checked yet.
    pub missing: i64,
}


fn candidates(conn: &Connection, ids: Option<&[i64]>) -> rusqlite::Result<Vec<Candidate>> {
    let mut params: Vec<Box<dyn ToSql>> = Vec::new();
    let scope = match ids {
        Some(ids) => {
            params.extend(ids.iter().map(|id| Box::new(*id) as Box<dyn ToSql>));
            format!("id IN ({})", vec!["?"; ids.len()].join(", "))
        }
        // The whole library: Navidrome songs only on request (each would be downloaded).
        None => "quality_at IS NULL AND path NOT LIKE 'navidrome:%'".into(),
    };
    let mut stmt = conn.prepare(&format!("SELECT id, path, format, bit_depth FROM tracks WHERE {scope} ORDER BY path"))?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params.iter().map(|p| p.as_ref())), |r| {
        Ok(Candidate { id: r.get(0)?, path: PathBuf::from(r.get::<_, String>(1)?), format: r.get(2)?, bits: r.get(3)? })
    })?;
    rows.collect()
}

fn store(conn: &Connection, id: i64, m: Option<&Measured>) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE tracks SET quality_at = ?2, dr = ?3, quality_cutoff = ?4, quality_bits = ?5, quality_verdict = ?6 WHERE id = ?1",
    )?
    .execute(params![
        id,
        now(),
        m.and_then(|m| m.dr),
        m.and_then(|m| m.cutoff_hz),
        m.and_then(|m| m.effective_bits),
        // A file that could not be decoded is marked as checked without a verdict.
        m.map(|m| m.verdict.as_str()),
    ])?;
    Ok(())
}

fn missing(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT COUNT(*) FROM tracks WHERE quality_at IS NULL", [], |r| r.get(0))
}

fn run(db_path: &Path, ids: Option<Vec<i64>>, cancel: &AtomicBool, app: &AppHandle) -> Result<QualitySummary, String> {
    let conn = db::open(db_path).map_err(|e| e.to_string())?;
    let list = candidates(&conn, ids.as_deref()).map_err(|e| e.to_string())?;
    let total = list.len();
    let mut s = QualitySummary { total, ..Default::default() };
    let _ = app.emit(EVENT_PROGRESS, QualityProgress { done: 0, total });
    // Half the cores: the app (and playback) must stay smooth.
    let threads = std::thread::available_parallelism().map(|n| (n.get() / 2).max(1)).unwrap_or(1);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().map_err(|e| e.to_string())?;
    for chunk in list.chunks(threads * 2) {
        if cancel.load(Ordering::SeqCst) {
            s.cancelled = true;
            break;
        }
        let results: Vec<Result<Measured, String>> =
            pool.install(|| chunk.par_iter().map(|c| measure(&c.path, &c.format, c.bits, cancel)).collect());
        if cancel.load(Ordering::SeqCst) {
            s.cancelled = true;
            break;
        }
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        for (c, r) in chunk.iter().zip(&results) {
            match r {
                Ok(m) => {
                    store(&tx, c.id, Some(m)).map_err(|e| e.to_string())?;
                    s.suspicious += matches!(m.verdict, Verdict::Lossy | Verdict::Upsampled | Verdict::Padded) as usize;
                }
                Err(e) => {
                    eprintln!("quality check {}: {e}", c.path.display());
                    store(&tx, c.id, None).map_err(|e| e.to_string())?;
                    s.failed += 1;
                }
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        s.done += chunk.len();
        let _ = app.emit(EVENT_PROGRESS, QualityProgress { done: s.done, total });
    }
    Ok(s)
}

#[tauri::command]
pub fn quality_status(lib: State<'_, Library>) -> Result<QualityStatus, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    Ok(QualityStatus { running: lib.quality.running.load(Ordering::SeqCst), missing: missing(&conn).map_err(|e| e.to_string())? })
}

/// Checks the given tracks (again), or all not checked yet.
#[tauri::command]
pub fn quality_start(track_ids: Option<Vec<i64>>, app: AppHandle, lib: State<'_, Library>) -> Result<(), String> {
    if lib.quality.running.swap(true, Ordering::SeqCst) {
        return Err(err0("analysis.running"));
    }
    lib.quality.cancel.store(false, Ordering::SeqCst);
    let db_path = lib.db_path.clone();
    let running = lib.quality.running.clone();
    let cancel = lib.quality.cancel.clone();
    let spawned = std::thread::Builder::new().name("quality".into()).spawn(move || {
        let result = run(&db_path, track_ids, &cancel, &app);
        running.store(false, Ordering::SeqCst);
        let _ = app.emit(EVENT_FINISHED, result);
    });
    if let Err(e) = spawned {
        lib.quality.running.store(false, Ordering::SeqCst);
        return Err(e.to_string());
    }
    Ok(())
}

#[tauri::command]
pub fn quality_cancel(lib: State<'_, Library>) {
    lib.quality.cancel.store(true, Ordering::SeqCst);
}

/// Spectrogram of a track (binary, see `spectrogram`).
#[tauri::command]
pub async fn quality_spectrogram(track_id: i64, lib: State<'_, Library>) -> Result<tauri::ipc::Response, String> {
    let (path, duration_ms): (String, i64) = {
        let conn = lib.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT path, duration_ms FROM tracks WHERE id = ?1", [track_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?
    };
    let bytes = tauri::async_runtime::spawn_blocking(move || spectrogram(Path::new(&path), duration_ms.max(0) as u64, 600, 256))
        .await
        .map_err(|e| e.to_string())??;
    Ok(tauri::ipc::Response::new(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, rate: u32, secs: f32, amp: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize).map(|i| amp * (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin()).collect()
    }

    #[test]
    fn dr_of_a_sine_and_of_a_dynamic_signal() {
        // A steady full-scale sine: peak = RMS×√2 → DR 0 by the meter's definition.
        let x = sine(1_000.0, 44_100, 30.0, 1.0);
        let mut m = DrMeter::new(44_100, 1);
        m.push(&x);
        assert_eq!(m.finish(), Some(0));
        // Quiet passages with a loud peak now and then: high DR.
        let mut y = sine(1_000.0, 44_100, 30.0, 0.05);
        for k in 0..10 {
            y[k * 44_100 * 3 + 100] = 0.9;
        }
        let mut m = DrMeter::new(44_100, 1);
        m.push(&y);
        assert!(m.finish().unwrap() >= 20);
    }

    #[test]
    fn spectrogram_of_dsd_shows_the_tone() {
        use crate::playback::dsd::{DSD64, tests::{sigma_delta, write_dsf}};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.dsf");
        let tone = sigma_delta(10_000.0, 0.4, DSD64, 2.0);
        write_dsf(&path, &tone, &tone);
        // Few columns: jumps from window to window. Many: reads everything.
        for (cols, rows) in [(10, 64), (100, 64)] {
            let out = spectrogram(&path, 2_000, cols, rows).unwrap();
            let want = (10_000.0 / 44_100.0 * rows as f32) as usize;
            for col in 1..cols - 1 {
                let level = |row: usize| out[8 + (rows - 1 - row) * cols + col];
                let loudest = (0..rows).max_by_key(|&r| level(r)).unwrap();
                assert_eq!(loudest, want, "{cols} columns, column {col}");
                assert!(level(want) > 200 && level(want / 2) < 150, "{cols} columns, column {col}");
            }
        }
    }

    /// Time for a real file: `set QUALITY_FILE=C:\\path\\song.dsf` then
    /// `cargo test spectrogram_time -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn spectrogram_time() {
        let path = PathBuf::from(std::env::var("QUALITY_FILE").expect("set QUALITY_FILE"));
        let ms = std::env::var("QUALITY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(240_000);
        let start = std::time::Instant::now();
        let out = spectrogram(&path, ms, 600, 256).unwrap();
        let dark = (0..600).filter(|c| (0..256).all(|r| out[8 + r * 600 + c] == 0)).count();
        println!("{:?}, {dark} empty columns", start.elapsed());
    }

    /// Pink-ish noise with a brick wall at `cut` Hz (built in the frequency domain), plus a tiny
    /// noise floor like dither.
    fn noise_spectrum(rate: u32, cut: f32) -> Vec<f32> {
        let n = 1 << 18;
        let mut seed = 7u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let mut spec = vec![Complex::<f32>::default(); n];
        for k in 1..n / 2 {
            let f = k as f32 * rate as f32 / n as f32;
            if f < cut {
                let phase = rnd() * std::f32::consts::TAU;
                let amp = 1.0 / f.sqrt();
                spec[k] = Complex::from_polar(amp, phase);
                spec[n - k] = spec[k].conj();
            }
        }
        FftPlanner::new().plan_fft_inverse(n).process(&mut spec);
        let peak = spec.iter().map(|c| c.re.abs()).fold(0.0, f32::max);
        let x: Vec<f32> = spec.iter().map(|c| 0.5 * c.re / peak + (rnd() - 0.5) * 1e-5).collect();
        let mut s = SpectrumAverage::new();
        s.push(&x);
        s.db()
    }

    #[test]
    fn hard_cuts_are_found_and_natural_bandwidth_is_not() {
        let lossy = noise_spectrum(44_100, 16_000.0);
        let cut = find_cutoff(&lossy, 44_100).expect("cut at 16 kHz");
        assert!((15_500..16_500).contains(&cut), "{cut}");
        assert_eq!(verdict("FLAC", 44_100, Some(16), Some(cut), None), Verdict::Lossy);

        let full = noise_spectrum(44_100, 21_500.0);
        assert_eq!(find_cutoff(&full, 44_100), None);

        let up = noise_spectrum(96_000, 22_000.0);
        let cut = find_cutoff(&up, 96_000).expect("cut at 22 kHz");
        assert_eq!(verdict("FLAC", 96_000, Some(24), Some(cut), None), Verdict::Upsampled);
    }

    /// Real files: `set QUALITY_FILES=a.flac;b.mp3` then
    /// `cargo test --release quality::tests::real_files -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_files() {
        let files = std::env::var("QUALITY_FILES").unwrap_or_default();
        for f in files.split(';').filter(|f| !f.is_empty()) {
            let p = Path::new(f);
            let format = match p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
                "flac" => "FLAC",
                "mp3" => "MP3",
                _ => "?",
            }
            .to_string();
            let bits = crate::library::tags::read(p).ok().and_then(|m| m.bit_depth);
            let t = std::time::Instant::now();
            let m = measure(p, &format, bits, &AtomicBool::new(false));
            println!("{:?} {:?} in {:?}: {}", m.as_ref().map(|m| (m.dr, m.cutoff_hz, m.effective_bits, m.verdict)), bits, t.elapsed(), p.file_name().unwrap().to_string_lossy());
        }
    }

    #[test]
    fn verdicts() {
        assert_eq!(verdict("MP3", 44_100, None, Some(16_000), None), Verdict::NotApplicable);
        assert_eq!(verdict("FLAC", 96_000, Some(24), None, Some(16)), Verdict::Padded);
        assert_eq!(verdict("FLAC", 96_000, Some(24), Some(40_000), None), Verdict::Ok);
        assert_eq!(verdict("FLAC", 44_100, Some(16), None, None), Verdict::Ok);
    }
}
