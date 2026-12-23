//! Loudness measurement for ReplayGain, by hand only (Settings, right-click): ITU-R BS.1770-4 /
//! EBU R128 like foobar2000, rsgain or MusicBee measure it.
//! - K-weighting (high shelf + high pass) per channel, 400 ms blocks with 75 % overlap,
//!   absolute gate −70 LUFS, relative gate −10 LU.
//! - True peak with 4× (below 96 kHz) or 2× (below 192 kHz) oversampling, so peaks between the
//!   samples count for the clipping protection.
//! - ReplayGain 2 reference: gain = −18 LUFS − loudness.
//!
//! Track loudness is computed exactly from the blocks. For the album, the blocks of all its tracks
//! are gated together (not the mean of the track values): every track keeps a histogram of its
//! block loudness in 0.1 LU steps (`loudness_hist`), as libebur128's histogram mode does, so an
//! album can be computed again without decoding when one of its tracks is measured anew.
//!
//! Results go into `tracks.analyzed_rg_*`; tags with ReplayGain win unless "prefer own measurement"
//! is set (see `PlayableTrack`). The scanner clears a track's values when the file changes.

use super::Library;
use crate::db;
use crate::errors::err0;
use crate::playback::decoder::TrackDecoder;
use crate::util::now;
use rayon::prelude::*;
use rusqlite::{Connection, ToSql, params};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, State};

pub const EVENT_PROGRESS: &str = "library://loudness-progress";
pub const EVENT_FINISHED: &str = "library://loudness-finished";

/// ReplayGain 2 reference loudness.
pub const REFERENCE_LUFS: f64 = -18.0;
const ABSOLUTE_GATE: f64 = -70.0;
const RELATIVE_GATE: f64 = -10.0;
/// Histogram: 0.1 LU bins from the absolute gate up to +10 LUFS.
const HIST_STEP: f64 = 0.1;
const HIST_BINS: usize = 800;
/// Taps per phase of the oversampling filter for the true peak.
const TP_TAPS: usize = 16;

#[derive(Default)]
pub struct LoudnessState {
    running: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

// ---------- Measurement ----------

/// Biquad, transposed direct form II, in f64 (the K filter's shelf is steep at low rates).
#[derive(Clone)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    #[inline]
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The two stages of the K filter for any sample rate (the formulas of libebur128, which give the
/// coefficients of BS.1770 exactly at 48 kHz).
fn k_filter(rate: u32) -> [Biquad; 2] {
    let fs = rate as f64;
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad {
        b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let high_pass = Biquad { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], z: [0.0; 2] };
    [shelf, high_pass]
}

/// Channel weights of BS.1770. Mono counts as dual mono (it plays on both speakers);
/// 5.1 in WAV order: L R C LFE Ls Rs, LFE left out, surrounds +1.5 dB.
fn weights(channels: usize) -> Vec<f64> {
    match channels {
        1 => vec![2.0],
        6 => vec![1.0, 1.0, 1.0, 0.0, 1.41, 1.41],
        n => vec![1.0; n],
    }
}

/// Polyphase interpolation filter for the true peak: windowed sinc, `factor` phases.
fn tp_filter(factor: usize) -> Vec<[f64; TP_TAPS]> {
    let len = factor * TP_TAPS;
    let centre = (len - 1) as f64 / 2.0;
    let mut phases = vec![[0.0; TP_TAPS]; factor];
    for (i, phase) in phases.iter_mut().enumerate() {
        for (j, c) in phase.iter_mut().enumerate() {
            let n = (j * factor + i) as f64 - centre;
            let x = n / factor as f64;
            let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
            let window = 0.5 + 0.5 * (std::f64::consts::PI * n / (centre + 1.0)).cos();
            *c = sinc * window;
        }
    }
    // Each phase sums to 1: a DC signal keeps its level.
    for phase in &mut phases {
        let sum: f64 = phase.iter().sum();
        phase.iter_mut().for_each(|c| *c /= sum);
    }
    phases
}

/// Measures one stream. Feed interleaved samples with `push`, then `finish`.
pub struct Meter {
    channels: usize,
    filters: Vec<[Biquad; 2]>,
    weights: Vec<f64>,
    /// Samples (per channel) in 100 ms.
    step_len: usize,
    step_pos: usize,
    step_sum: f64,
    /// Weighted energy of the last four 100 ms steps.
    steps: [f64; 4],
    steps_seen: usize,
    /// Mean square of every 400 ms block.
    blocks: Vec<f64>,
    tp_phases: Vec<[f64; TP_TAPS]>,
    /// Last `TP_TAPS` samples per channel (ring buffer) for the oversampling.
    tp_history: Vec<[f64; TP_TAPS]>,
    tp_pos: usize,
    peak: f64,
}

impl Meter {
    pub fn new(rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        let factor = if rate < 96_000 { 4 } else if rate < 192_000 { 2 } else { 1 };
        Meter {
            channels,
            filters: (0..channels).map(|_| k_filter(rate)).collect(),
            weights: weights(channels),
            step_len: ((rate as f64 * 0.1).round() as usize).max(1),
            step_pos: 0,
            step_sum: 0.0,
            steps: [0.0; 4],
            steps_seen: 0,
            blocks: Vec::new(),
            tp_phases: if factor > 1 { tp_filter(factor) } else { Vec::new() },
            tp_history: vec![[0.0; TP_TAPS]; channels],
            tp_pos: 0,
            peak: 0.0,
        }
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        for frame in interleaved.chunks_exact(self.channels) {
            let mut energy = 0.0;
            for (c, &x) in frame.iter().enumerate() {
                let x = x as f64;
                let [shelf, high_pass] = &mut self.filters[c];
                let y = high_pass.run(shelf.run(x));
                energy += self.weights[c] * y * y;
                self.peak = self.peak.max(x.abs());
                if !self.tp_phases.is_empty() {
                    self.tp_history[c][self.tp_pos] = x;
                }
            }
            if !self.tp_phases.is_empty() {
                self.tp_pos = (self.tp_pos + 1) % TP_TAPS;
                // Between-sample peaks can only be high near a loud sample: skip the quiet parts.
                if frame.iter().any(|&x| x.abs() as f64 > self.peak * 0.5) {
                    self.true_peak_step();
                }
            }
            self.step_sum += energy;
            self.step_pos += 1;
            if self.step_pos == self.step_len {
                self.close_step();
            }
        }
    }

    fn true_peak_step(&mut self) {
        for c in 0..self.channels {
            let h = &self.tp_history[c];
            for phase in &self.tp_phases {
                let mut y = 0.0;
                for (j, coef) in phase.iter().enumerate() {
                    // Newest sample first.
                    y += coef * h[(self.tp_pos + TP_TAPS - 1 - j) % TP_TAPS];
                }
                self.peak = self.peak.max(y.abs());
            }
        }
    }

    fn close_step(&mut self) {
        self.steps.rotate_left(1);
        self.steps[3] = self.step_sum;
        self.step_sum = 0.0;
        self.step_pos = 0;
        self.steps_seen += 1;
        if self.steps_seen >= 4 {
            self.blocks.push(self.steps.iter().sum::<f64>() / (4 * self.step_len) as f64);
        }
    }

    pub fn finish(self) -> Option<Measurement> {
        let loudness = integrated(&self.blocks)?;
        let mut hist = vec![0u32; HIST_BINS];
        for &z in &self.blocks {
            if let Some(bin) = hist_bin(block_lufs(z)) {
                hist[bin] += 1;
            }
        }
        Some(Measurement { loudness, peak: self.peak, hist })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Measurement {
    /// Integrated loudness in LUFS.
    pub loudness: f64,
    /// True peak, linear (1.0 = full scale; can be above).
    pub peak: f64,
    /// Block loudness histogram for the album (see the module comment).
    pub hist: Vec<u32>,
}

impl Measurement {
    pub fn gain(&self) -> f64 {
        REFERENCE_LUFS - self.loudness
    }
}

fn block_lufs(z: f64) -> f64 {
    -0.691 + 10.0 * z.max(1e-20).log10()
}

fn lufs_energy(l: f64) -> f64 {
    10f64.powf((l + 0.691) / 10.0)
}

fn hist_bin(l: f64) -> Option<usize> {
    (l >= ABSOLUTE_GATE).then(|| (((l - ABSOLUTE_GATE) / HIST_STEP) as usize).min(HIST_BINS - 1))
}

/// Integrated loudness of block mean squares with both gates; None for silence or < 400 ms.
pub fn integrated(blocks: &[f64]) -> Option<f64> {
    let loud: Vec<f64> = blocks.iter().copied().filter(|&z| block_lufs(z) >= ABSOLUTE_GATE).collect();
    if loud.is_empty() {
        return None;
    }
    let threshold = block_lufs(loud.iter().sum::<f64>() / loud.len() as f64) + RELATIVE_GATE;
    let gated: Vec<f64> = loud.into_iter().filter(|&z| block_lufs(z) >= threshold).collect();
    (!gated.is_empty()).then(|| block_lufs(gated.iter().sum::<f64>() / gated.len() as f64))
}

/// Integrated loudness of several tracks' histograms together (the album).
pub fn integrated_hist<'a>(hists: impl IntoIterator<Item = &'a [u32]>) -> Option<f64> {
    let mut sum = vec![0u64; HIST_BINS];
    for h in hists {
        for (s, &n) in sum.iter_mut().zip(h) {
            *s += n as u64;
        }
    }
    let centre = |i: usize| ABSOLUTE_GATE + (i as f64 + 0.5) * HIST_STEP;
    let mean = |from: usize| {
        let (mut n, mut e) = (0u64, 0.0);
        for (i, &c) in sum.iter().enumerate().skip(from) {
            n += c;
            e += c as f64 * lufs_energy(centre(i));
        }
        (n > 0).then(|| block_lufs(e / n as f64))
    };
    let ungated = mean(0)?;
    let from = hist_bin(ungated + RELATIVE_GATE).unwrap_or(0);
    mean(from)
}

/// Decodes the whole file and measures it.
pub fn measure(path: &Path, cancel: &AtomicBool) -> Result<Measurement, String> {
    let mut dec = TrackDecoder::open(path)?;
    let mut meter = Meter::new(dec.sample_rate, dec.channels.max(1));
    let mut chunk = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        chunk.clear();
        if !dec.next_chunk(&mut chunk)? {
            break;
        }
        meter.push(&chunk);
    }
    meter.finish().ok_or_else(|| "silent".into())
}

fn hist_to_blob(hist: &[u32]) -> Vec<u8> {
    // Sparse: (u16 bin, u32 count) little endian, only bins with blocks.
    let mut out = Vec::new();
    for (i, &n) in hist.iter().enumerate().filter(|(_, n)| **n > 0) {
        out.extend_from_slice(&(i as u16).to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
    }
    out
}

fn hist_from_blob(blob: &[u8]) -> Vec<u32> {
    let mut hist = vec![0u32; HIST_BINS];
    for e in blob.as_chunks::<6>().0 {
        let bin = u16::from_le_bytes([e[0], e[1]]) as usize;
        if bin < HIST_BINS {
            hist[bin] = u32::from_le_bytes([e[2], e[3], e[4], e[5]]);
        }
    }
    hist
}

// ---------- Database ----------

/// Local files only: Navidrome songs and radio cannot be decoded here.
const LOCAL: &str = "path NOT LIKE 'navidrome:%'";

struct Candidate {
    id: i64,
    path: PathBuf,
    album_id: Option<i64>,
}

fn candidates(conn: &Connection, ids: Option<&[i64]>) -> rusqlite::Result<Vec<Candidate>> {
    let mut params: Vec<Box<dyn ToSql>> = Vec::new();
    let scope = match ids {
        Some(ids) => {
            params.extend(ids.iter().map(|id| Box::new(*id) as Box<dyn ToSql>));
            format!("id IN ({}) AND {LOCAL}", vec!["?"; ids.len()].join(", "))
        }
        None => format!("loudness_at IS NULL AND {LOCAL}"),
    };
    let mut stmt = conn.prepare(&format!("SELECT id, path, album_id FROM tracks WHERE {scope} ORDER BY path"))?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params.iter().map(|p| p.as_ref())), |r| {
        Ok(Candidate { id: r.get(0)?, path: PathBuf::from(r.get::<_, String>(1)?), album_id: r.get(2)? })
    })?;
    rows.collect()
}

fn store(conn: &Connection, id: i64, m: Option<&Measurement>) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE tracks SET loudness_at = ?2, analyzed_rg_track_gain = ?3, analyzed_rg_track_peak = ?4, loudness_hist = ?5
         WHERE id = ?1",
    )?
    .execute(params![id, now(), m.map(|m| m.gain()), m.map(|m| m.peak), m.map(|m| hist_to_blob(&m.hist))])?;
    Ok(())
}

/// Album gain and peak from its tracks' histograms, only when every local track of the album is
/// measured (otherwise the album value would change with each track; playback then falls back to
/// the track value).
pub fn update_album(conn: &Connection, album_id: i64) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT loudness_at IS NOT NULL, loudness_hist, analyzed_rg_track_peak FROM tracks WHERE album_id = ?1 AND {LOCAL}"
    ))?;
    let rows: Vec<(bool, Option<Vec<u8>>, Option<f64>)> =
        stmt.query_map([album_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    let complete = !rows.is_empty() && rows.iter().all(|(done, _, _)| *done);
    let hists: Vec<Vec<u32>> = rows.iter().filter_map(|(_, h, _)| h.as_deref().map(hist_from_blob)).collect();
    let album = complete.then(|| integrated_hist(hists.iter().map(|h| h.as_slice()))).flatten();
    let peak = rows.iter().filter_map(|(_, _, p)| *p).fold(None, |m: Option<f64>, p| Some(m.map_or(p, |m| m.max(p))));
    conn.prepare_cached(&format!(
        "UPDATE tracks SET analyzed_rg_album_gain = ?2, analyzed_rg_album_peak = ?3 WHERE album_id = ?1 AND {LOCAL}"
    ))?
    .execute(params![album_id, album.map(|l| REFERENCE_LUFS - l), album.and(peak)])?;
    Ok(())
}

fn missing(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row(&format!("SELECT COUNT(*) FROM tracks WHERE loudness_at IS NULL AND {LOCAL}"), [], |r| r.get(0))
}

// ---------- Job ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessProgress {
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessSummary {
    pub done: usize,
    pub total: usize,
    pub failed: usize,
    pub cancelled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessStatus {
    pub running: bool,
    /// Local tracks not measured yet.
    pub missing: i64,
}

fn run(db_path: &Path, ids: Option<Vec<i64>>, cancel: &AtomicBool, app: &AppHandle) -> Result<LoudnessSummary, String> {
    let conn = db::open(db_path).map_err(|e| e.to_string())?;
    let list = candidates(&conn, ids.as_deref()).map_err(|e| e.to_string())?;
    let total = list.len();
    let mut s = LoudnessSummary { total, ..Default::default() };
    let _ = app.emit(EVENT_PROGRESS, LoudnessProgress { done: 0, total });
    // Half the cores: the app (and playback) must stay smooth.
    let threads = std::thread::available_parallelism().map(|n| (n.get() / 2).max(1)).unwrap_or(1);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().map_err(|e| e.to_string())?;
    let mut albums = BTreeSet::new();
    for chunk in list.chunks(threads * 2) {
        if cancel.load(Ordering::SeqCst) {
            s.cancelled = true;
            break;
        }
        let results: Vec<Result<Measurement, String>> = pool.install(|| chunk.par_iter().map(|c| measure(&c.path, cancel)).collect());
        if cancel.load(Ordering::SeqCst) {
            s.cancelled = true;
            break;
        }
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        for (c, r) in chunk.iter().zip(&results) {
            if let Err(e) = r {
                eprintln!("loudness {}: {e}", c.path.display());
                s.failed += 1;
            }
            // A file that could not be decoded (or is silent) counts as measured without values.
            store(&tx, c.id, r.as_ref().ok()).map_err(|e| e.to_string())?;
            albums.extend(c.album_id);
        }
        tx.commit().map_err(|e| e.to_string())?;
        s.done += chunk.len();
        let _ = app.emit(EVENT_PROGRESS, LoudnessProgress { done: s.done, total });
    }
    // Albums of everything measured, also after cancelling (incomplete albums get no album value).
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for id in albums {
        update_album(&tx, id).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(s)
}

#[tauri::command]
pub fn loudness_status(lib: State<'_, Library>) -> Result<LoudnessStatus, String> {
    let conn = lib.conn.lock().map_err(|e| e.to_string())?;
    Ok(LoudnessStatus { running: lib.loudness.running.load(Ordering::SeqCst), missing: missing(&conn).map_err(|e| e.to_string())? })
}

/// Measures the given tracks (again), or all not measured yet.
#[tauri::command]
pub fn loudness_start(track_ids: Option<Vec<i64>>, app: AppHandle, lib: State<'_, Library>) -> Result<(), String> {
    if lib.loudness.running.swap(true, Ordering::SeqCst) {
        return Err(err0("analysis.running"));
    }
    lib.loudness.cancel.store(false, Ordering::SeqCst);
    let db_path = lib.db_path.clone();
    let running = lib.loudness.running.clone();
    let cancel = lib.loudness.cancel.clone();
    let spawned = std::thread::Builder::new().name("loudness".into()).spawn(move || {
        let result = run(&db_path, track_ids, &cancel, &app);
        running.store(false, Ordering::SeqCst);
        let _ = app.emit(EVENT_FINISHED, result);
    });
    if let Err(e) = spawned {
        lib.loudness.running.store(false, Ordering::SeqCst);
        return Err(e.to_string());
    }
    Ok(())
}

#[tauri::command]
pub fn loudness_cancel(lib: State<'_, Library>) {
    lib.loudness.cancel.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Stereo sine, both channels alike, at `dbfs` peak level.
    fn tone(freq: f64, rate: u32, secs: f64, dbfs: f64) -> Vec<f32> {
        let amp = 10f64.powf(dbfs / 20.0);
        let n = (rate as f64 * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let x = (amp * (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin()) as f32;
                [x, x]
            })
            .collect()
    }

    fn loudness(parts: &[(f64, f64)], rate: u32) -> f64 {
        let mut m = Meter::new(rate, 2);
        for &(secs, db) in parts {
            m.push(&tone(1000.0, rate, secs, db));
        }
        m.finish().unwrap().loudness
    }

    #[test]
    fn k_filter_matches_bs1770_at_48k() {
        let [shelf, hp] = k_filter(48_000);
        let close = |a: f64, b: f64| (a - b).abs() < 1e-8;
        assert!(close(shelf.b[0], 1.53512485958697) && close(shelf.b[1], -2.69169618940638) && close(shelf.b[2], 1.19839281085285));
        assert!(close(shelf.a[0], -1.69065929318241) && close(shelf.a[1], 0.73248077421585));
        assert!(close(hp.a[0], -1.99004745483398) && close(hp.a[1], 0.99007225036621));
    }

    /// EBU Tech 3341, cases 1 and 2: 1 kHz stereo at −23 / −33 dBFS reads −23 / −33 LUFS.
    #[test]
    fn ebu_3341_steady_tones() {
        for rate in [44_100, 48_000, 96_000] {
            assert!((loudness(&[(20.0, -23.0)], rate) + 23.0).abs() < 0.1, "{rate}");
            assert!((loudness(&[(20.0, -33.0)], rate) + 33.0).abs() < 0.1, "{rate}");
        }
    }

    /// EBU Tech 3341, cases 3 and 4: the gates keep quiet parts out.
    #[test]
    fn ebu_3341_gating() {
        let l = loudness(&[(10.0, -36.0), (60.0, -23.0), (10.0, -36.0)], RATE);
        assert!((l + 23.0).abs() < 0.1, "{l}");
        let l = loudness(&[(10.0, -72.0), (10.0, -36.0), (60.0, -23.0), (10.0, -36.0), (10.0, -72.0)], RATE);
        assert!((l + 23.0).abs() < 0.1, "{l}");
    }

    #[test]
    fn mono_counts_as_dual_mono() {
        let stereo = tone(1000.0, RATE, 10.0, -23.0);
        let mono: Vec<f32> = stereo.iter().step_by(2).copied().collect();
        let mut m = Meter::new(RATE, 1);
        m.push(&mono);
        assert!((m.finish().unwrap().loudness + 23.0).abs() < 0.1);
    }

    /// A sine at a quarter of the rate, sampled 45° off its crests: the samples reach only
    /// −3 dB, the true peak is full scale.
    #[test]
    fn true_peak_finds_peaks_between_samples() {
        let n = RATE as usize * 2;
        let x: Vec<f32> = (0..n)
            .flat_map(|i| {
                let v = (std::f64::consts::FRAC_PI_2 * i as f64 + std::f64::consts::FRAC_PI_4).sin() as f32;
                [v, v]
            })
            .collect();
        let sample_peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((sample_peak - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.001);
        let mut m = Meter::new(RATE, 2);
        m.push(&x);
        let peak = m.finish().unwrap().peak;
        assert!((20.0 * peak.log10()).abs() < 0.2, "true peak {peak}");
    }

    #[test]
    fn silence_and_short_files_have_no_loudness() {
        let mut m = Meter::new(RATE, 2);
        m.push(&vec![0.0; RATE as usize * 4]);
        assert!(m.finish().is_none());
        let mut m = Meter::new(RATE, 2);
        m.push(&tone(1000.0, RATE, 0.3, -20.0));
        assert!(m.finish().is_none());
    }

    /// The album is gated over all blocks: a quiet track counts less than in a mean of the
    /// track values, and the histogram agrees with the exact computation.
    #[test]
    fn album_from_histograms() {
        let mut a = Meter::new(RATE, 2);
        a.push(&tone(1000.0, RATE, 60.0, -20.0));
        let a = a.finish().unwrap();
        let mut b = Meter::new(RATE, 2);
        b.push(&tone(1000.0, RATE, 60.0, -26.0));
        let b = b.finish().unwrap();
        let album = integrated_hist([a.hist.as_slice(), b.hist.as_slice()]).unwrap();
        // Energy mean of −20 and −26 LUFS, both above the relative gate.
        let expected = block_lufs((lufs_energy(-20.0) + lufs_energy(-26.0)) / 2.0);
        assert!((album - expected).abs() < 0.1, "{album} vs {expected}");
        assert!((integrated_hist([a.hist.as_slice()]).unwrap() - a.loudness).abs() < 0.1);
        assert_eq!(hist_from_blob(&hist_to_blob(&a.hist)), a.hist);
    }

    #[test]
    fn album_value_only_when_complete() {
        let conn = crate::db::open_in_memory().unwrap();
        conn.execute_batch(
            "INSERT INTO albums (id, artist, title, artist_key, title_key) VALUES (1, 'A', 'X', 'a', 'x');
             INSERT INTO tracks (id, path, title, artist, album_artist, album, album_id, format, added_at, file_size, file_mtime) VALUES
               (1, 'a.flac', 'a', 'A', 'A', 'X', 1, 'FLAC', 0, 0, 0), (2, 'b.flac', 'b', 'A', 'A', 'X', 1, 'FLAC', 0, 0, 0);",
        )
        .unwrap();
        let mut m = Meter::new(RATE, 2);
        m.push(&tone(1000.0, RATE, 20.0, -20.0));
        let m = m.finish().unwrap();
        store(&conn, 1, Some(&m)).unwrap();
        update_album(&conn, 1).unwrap();
        let album: Option<f64> = conn.query_row("SELECT analyzed_rg_album_gain FROM tracks WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(album, None);
        store(&conn, 2, Some(&m)).unwrap();
        update_album(&conn, 1).unwrap();
        let (gain, peak): (f64, f64) =
            conn.query_row("SELECT analyzed_rg_album_gain, analyzed_rg_album_peak FROM tracks WHERE id = 2", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert!((gain - m.gain()).abs() < 0.1 && (peak - m.peak).abs() < 1e-9);
        assert_eq!(missing(&conn).unwrap(), 0);
    }

    /// Against a reference tool on real files: `LOUDNESS_FILE=<audio, or a .txt with one path per
    /// line> cargo test --release loudness_of_a_file -- --ignored --nocapture`, compare with e.g.
    /// `ffmpeg -i <audio> -af ebur128=peak=true -f null -` or ReplayGain tags written by rsgain.
    #[test]
    #[ignore]
    fn loudness_of_a_file() {
        let arg = std::env::var("LOUDNESS_FILE").unwrap();
        let paths: Vec<String> = if arg.ends_with(".txt") {
            std::fs::read_to_string(&arg).unwrap().lines().filter(|l| !l.trim().is_empty()).map(String::from).collect()
        } else {
            vec![arg]
        };
        for path in paths {
            let t = std::time::Instant::now();
            match measure(Path::new(&path), &AtomicBool::new(false)) {
                Ok(m) => println!(
                    "{path}\t{:.2} LUFS\ttrue peak {:.3}\tgain {:+.2} dB\t{:.2} s",
                    m.loudness, m.peak, m.gain(), t.elapsed().as_secs_f64()
                ),
                Err(e) => println!("{path}\terror {e}"),
            }
        }
    }
}
