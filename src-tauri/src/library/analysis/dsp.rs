//! Tempo and key estimation from mono audio.
//!
//! - Tempo: spectral flux as onset strength, its autocorrelation summed over the beat's multiples
//!   (comb), weighted towards 120 BPM so the octave is usually the one people count.
//! - Danceability: how much of the onset signal repeats with the beat, plus the stationarity of
//!   the loudness (detrended fluctuation analysis) and the tempo (see `danceability`).
//! - Key: chromagram (energy per pitch class, 55 Hz – 1.76 kHz) correlated with the
//!   Krumhansl–Kessler major and minor profiles in all 12 transpositions.

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

/// Rate the analysis works at (after decimation), roughly.
pub const TARGET_RATE: f64 = 11025.0;

/// Integer decimation factor that brings `rate` close to `TARGET_RATE`.
pub fn decimation(rate: u32) -> usize {
    ((rate as f64 / TARGET_RATE).round() as usize).max(1)
}

/// Low-pass filter (windowed sinc) for decimation by `factor`.
pub struct Decimator {
    factor: usize,
    taps: Vec<f32>,
    /// Input not yet consumed, starting at the next output's first tap.
    buf: Vec<f32>,
}

impl Decimator {
    pub fn new(factor: usize) -> Self {
        let n = if factor == 1 { 1 } else { 16 * factor + 1 };
        let cutoff = 0.45 / factor as f64;
        let mid = (n / 2) as f64;
        let mut taps: Vec<f32> = (0..n)
            .map(|i| {
                let x = i as f64 - mid;
                let sinc = if x == 0.0 { 2.0 * cutoff } else { (2.0 * std::f64::consts::PI * cutoff * x).sin() / (std::f64::consts::PI * x) };
                let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n as f64 - 1.0).max(1.0)).cos();
                (sinc * if n == 1 { 1.0 } else { w }) as f32
            })
            .collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Decimator { factor, buf: vec![0.0; n - 1], taps }
    }

    /// Feeds mono samples, appends decimated ones to `out`.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let n = self.taps.len();
        self.buf.extend_from_slice(input);
        let mut pos = 0;
        while pos + n <= self.buf.len() {
            out.push(self.buf[pos..pos + n].iter().zip(&self.taps).map(|(a, b)| a * b).sum());
            pos += self.factor;
        }
        self.buf.drain(..pos);
    }
}

fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()) as f32).collect()
}

/// Magnitude spectra of frames of `size`, every `hop` samples.
fn spectra(x: &[f32], size: usize, hop: usize, mut each: impl FnMut(&[f32])) {
    if x.len() < size {
        return;
    }
    let fft = FftPlanner::<f32>::new().plan_fft_forward(size);
    let window = hann(size);
    let mut buf = vec![Complex::new(0.0, 0.0); size];
    let mut mag = vec![0.0f32; size / 2];
    let mut start = 0;
    while start + size <= x.len() {
        for (i, b) in buf.iter_mut().enumerate() {
            *b = Complex::new(x[start + i] * window[i], 0.0);
        }
        fft.process(&mut buf);
        for (m, b) in mag.iter_mut().zip(&buf) {
            *m = b.norm();
        }
        each(&mag);
        start += hop;
    }
}

const BPM_MIN: f64 = 60.0;
const BPM_MAX: f64 = 200.0;
const TEMPO_FRAME: usize = 1024;
const TEMPO_HOP: usize = 128;

/// Tempo in BPM (one decimal), `None` for silence or no steady pulse.
#[cfg(test)]
pub fn estimate_bpm(x: &[f32], rate: f64) -> Option<f64> {
    tempo(x, rate).map(|t| t.bpm)
}

pub struct Tempo {
    pub bpm: f64,
    /// Pulse of the bass (20–200 Hz onsets): their normalised autocorrelation at one or two beats
    /// (0–1), in 10 s windows, the value four in five windows reach. A kick that keeps going.
    pub bass_pulse: f64,
    /// The same for the highs (2–5.5 kHz, hi-hats and snare) over the whole excerpt.
    pub high_pulse: f64,
}

/// Positive change of the log spectrum in bins `lo..hi`.
fn flux(log: &[f32], prev: &[f32], lo: usize, hi: usize) -> f32 {
    log[lo..hi].iter().zip(&prev[lo..hi]).map(|(a, b)| (a - b).max(0.0)).sum()
}

/// Removes the slowly varying part (about half a second) of a flux curve, keeps the peaks.
fn detrend(flux: &[f32], fps: f64) -> Vec<f64> {
    let w = (fps * 0.25) as usize;
    (0..flux.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(w), (i + w + 1).min(flux.len()));
            let mean = flux[a..b].iter().map(|v| *v as f64).sum::<f64>() / (b - a) as f64;
            (flux[i] as f64 - mean).max(0.0)
        })
        .collect()
}

/// Normalised autocorrelation (0–1) of an onset curve at one or two beats of `lag` frames, each
/// the best of ±1 frame.
fn pulse_at(onset: &[f64], lag: usize) -> f64 {
    if lag == 0 || onset.len() < 2 * lag + 2 {
        return 0.0;
    }
    let m = onset.iter().sum::<f64>() / onset.len() as f64;
    let ac = |l: usize| onset.iter().zip(&onset[l..]).map(|(a, b)| a * b).sum::<f64>() / (onset.len() - l) as f64;
    let var = ac(0) - m * m;
    if var <= 1e-12 {
        return 0.0;
    }
    let near = |c: usize| (c - 1..=c + 1).map(ac).fold(f64::MIN, f64::max);
    ((near(lag).max(near(2 * lag)) - m * m) / var).clamp(0.0, 1.0)
}

pub fn tempo(x: &[f32], rate: f64) -> Option<Tempo> {
    // Onset strength: positive change of the log spectrum, all of it and in the bass and highs.
    let bin = rate / TEMPO_FRAME as f64;
    let half = TEMPO_FRAME / 2;
    let band = |lo_hz: f64, hi_hz: f64| (((lo_hz / bin) as usize).max(1), ((hi_hz / bin) as usize).clamp(2, half));
    let (bass, high) = (band(20.0, 200.0), band(2000.0, 5500.0));
    let mut prev: Vec<f32> = Vec::new();
    let (mut all, mut low, mut top) = (Vec::new(), Vec::new(), Vec::new());
    spectra(x, TEMPO_FRAME, TEMPO_HOP, |mag| {
        let log: Vec<f32> = mag.iter().map(|m| (1.0 + 100.0 * m).ln()).collect();
        if !prev.is_empty() {
            all.push(flux(&log, &prev, 0, half));
            low.push(flux(&log, &prev, bass.0, bass.1));
            top.push(flux(&log, &prev, high.0, high.1));
        }
        prev = log;
    });
    let fps = rate / TEMPO_HOP as f64;
    let onset = detrend(&all, fps);
    let energy: f64 = onset.iter().map(|v| v * v).sum();
    let lag_min = (fps * 60.0 / BPM_MAX).floor() as usize;
    let lag_max = (fps * 60.0 / BPM_MIN).ceil() as usize;
    if energy <= 1e-9 || onset.len() < lag_max * 4 + 2 {
        return None;
    }
    let acf: Vec<f64> = (0..=lag_max * 4 + 1)
        .map(|l| onset.iter().zip(&onset[l..]).map(|(a, b)| a * b).sum::<f64>() / (onset.len() - l) as f64)
        .collect();

    let score = |l: usize| -> f64 {
        let comb = acf[l] + 0.5 * acf[2 * l] + 0.25 * acf[4 * l];
        let bpm = fps * 60.0 / l as f64;
        let prior = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
        comb * prior
    };
    let best = (lag_min..=lag_max).max_by(|a, b| score(*a).total_cmp(&score(*b)))?;
    let mean = (lag_min..=lag_max).map(score).sum::<f64>() / (lag_max - lag_min + 1) as f64;
    if score(best) < mean * 1.15 {
        return None;
    }
    // Refine: the peaks at 1, 2 and 4 beats, each to a fraction of a frame.
    let mut sum = 0.0;
    let mut weight = 0.0;
    for k in [1usize, 2, 4] {
        let c = k * best;
        let (a, b) = ((c - k).max(1), (c + k).min(acf.len() - 2));
        let Some(p) = (a..=b).max_by(|x, y| acf[*x].total_cmp(&acf[*y])) else { continue };
        let (y0, y1, y2) = (acf[p - 1], acf[p], acf[p + 1]);
        let d = y0 - 2.0 * y1 + y2;
        let off = if d.abs() > 1e-12 { (0.5 * (y0 - y2) / d).clamp(-0.5, 0.5) } else { 0.0 };
        // Estimates of the beat lag, (p + off) / k, weighted by k: longer lags are more precise.
        sum += p as f64 + off;
        weight += k as f64;
    }
    let lag = sum / weight;
    let bpm = fps * 60.0 / lag;

    let beat = lag.round() as usize;
    let high_pulse = pulse_at(&detrend(&top, fps), beat);
    let low = detrend(&low, fps);
    let win = (fps * 10.0) as usize;
    let mut windows: Vec<f64> = (0..).map(|i| i * win / 2).take_while(|a| a + win <= low.len()).map(|a| pulse_at(&low[a..a + win], beat)).collect();
    windows.sort_by(f64::total_cmp);
    let bass_pulse = windows.get(((windows.len().max(1) - 1) as f64 * 0.2).round() as usize).copied().unwrap_or(0.0);
    Some(Tempo { bpm: (bpm * 10.0).round() / 10.0, bass_pulse, high_pulse })
}

/// Detrended fluctuation analysis of the loudness envelope (Streich & Herrera 2005, as in
/// Essentia's Danceability): the mean of 1/α over time scales of 0.31–8.8 s. A steady pulse keeps
/// the fluctuation from growing with the scale (small α, high value); free rhythm, breaks and
/// slow swells make it grow (large α, low value). About 0 to 3; `None` for silence.
pub fn dfa(x: &[f32], rate: f64) -> Option<f64> {
    // Standard deviation in frames of 10 ms.
    let frame = ((rate * 0.01).round() as usize).max(1);
    let s: Vec<f64> = x
        .chunks_exact(frame)
        .map(|f| {
            let m = f.iter().map(|v| *v as f64).sum::<f64>() / frame as f64;
            (f.iter().map(|v| (*v as f64 - m).powi(2)).sum::<f64>() / frame as f64).sqrt()
        })
        .collect();
    let n = s.len();
    let mean = s.iter().sum::<f64>() / n.max(1) as f64;
    if n < 2000 || mean < 1e-4 {
        return None;
    }
    // Integrated, mean-free profile, with prefix sums to fit lines over any window in O(1).
    let mut y = Vec::with_capacity(n);
    let mut acc = 0.0;
    for v in &s {
        acc += v - mean;
        y.push(acc);
    }
    let (mut sy, mut syy, mut siy) = (vec![0.0; n + 1], vec![0.0; n + 1], vec![0.0; n + 1]);
    for (i, v) in y.iter().enumerate() {
        sy[i + 1] = sy[i] + v;
        syy[i + 1] = syy[i] + v * v;
        siy[i + 1] = siy[i] + i as f64 * v;
    }
    // Mean squared residual of the least-squares line through y[a..a + t].
    let residual = |a: usize, t: usize| -> f64 {
        let tf = t as f64;
        let (s_y, s_yy) = (sy[a + t] - sy[a], syy[a + t] - syy[a]);
        // Positions relative to the window's start: Σi = t(t-1)/2, Σi² = (t-1)t(2t-1)/6.
        let s_iy = siy[a + t] - siy[a] - a as f64 * s_y;
        let (s_i, s_ii) = (tf * (tf - 1.0) / 2.0, (tf - 1.0) * tf * (2.0 * tf - 1.0) / 6.0);
        let sxx = s_ii - s_i * s_i / tf;
        let sxy = s_iy - s_i * s_y / tf;
        let syy_c = s_yy - s_y * s_y / tf;
        ((syy_c - sxy * sxy / sxx) / tf).max(0.0)
    };
    let mut taus = Vec::new();
    let mut tau = 31.0f64;
    while tau <= 880.0 && (tau as usize) < n {
        taus.push(tau as usize);
        tau *= 1.1;
    }
    taus.dedup();
    let f: Vec<f64> = taus
        .iter()
        .map(|&t| {
            let jump = (t / 50).max(1);
            let (mut sum, mut count) = (0.0, 0usize);
            let mut a = 0;
            while a + t <= n {
                sum += residual(a, t);
                count += 1;
                a += jump;
            }
            (sum / count as f64).sqrt()
        })
        .collect();
    let mut inv = Vec::new();
    for i in 0..f.len().saturating_sub(1) {
        if f[i] <= 0.0 || f[i + 1] <= 0.0 {
            continue;
        }
        let alpha = (f[i + 1] / f[i]).log10() / (taus[i + 1] as f64 / taus[i] as f64).log10();
        if alpha > 1e-3 {
            inv.push(1.0 / alpha);
        }
    }
    (!inv.is_empty()).then(|| inv.iter().sum::<f64>() / inv.len() as f64)
}

/// Danceability 0–100: the DFA value (log scale), the bass and high pulses and how close the
/// tempo is to 122 BPM (Gaussian over octaves, σ = half an octave). Weights fitted on about 90
/// tracks: 20 rated by hand (weighted 6×) and 70 by genre (dance styles 85, rock/punk/soul 50,
/// folk, jazz, classical, ambient 15). Typical error ±15 points; an estimate.
pub fn danceability(dfa: Option<f64>, tempo: Option<&Tempo>) -> Option<u8> {
    let d = dfa?.max(1e-6).ln();
    let v = -0.168
        + 0.182 * d
        + tempo.map_or(0.0, |t| {
            let closeness = (-0.5 * ((t.bpm / 122.0).log2() / 0.5).powi(2)).exp();
            0.273 * t.bass_pulse + 0.606 * t.high_pulse + 0.314 * closeness
        });
    Some((100.0 * v).clamp(0.0, 100.0).round() as u8)
}

const KEY_FRAME: usize = 8192;
const KEY_HOP: usize = 4096;
const KK_MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const KK_MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
/// Names as in the frontend (src/lib/keys.ts), indexed by pitch class from C.
const MAJOR_NAMES: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
const MINOR_NAMES: [&str; 12] = ["Cm", "Dbm", "Dm", "Ebm", "Em", "Fm", "F#m", "Gm", "Abm", "Am", "Bbm", "Bm"];

/// Energy per pitch class (C = 0), each frame normalised so loud passages don't dominate.
pub fn chroma(x: &[f32], rate: f64) -> [f64; 12] {
    let bin_hz = rate / KEY_FRAME as f64;
    // Pitch class and weight per bin: full weight at the semitone's centre, none between two.
    let bins: Vec<(usize, usize, f64)> = (1..KEY_FRAME / 2)
        .filter_map(|k| {
            let f = k as f64 * bin_hz;
            if !(55.0..=1760.0).contains(&f) {
                return None;
            }
            let midi = 69.0 + 12.0 * (f / 440.0).log2();
            let near = midi.round();
            let w = 1.0 - 2.0 * (midi - near).abs();
            (w > 0.0).then(|| (k, (near as i64).rem_euclid(12) as usize, w))
        })
        .collect();
    let mut total = [0.0f64; 12];
    spectra(x, KEY_FRAME, KEY_HOP, |mag| {
        let mut c = [0.0f64; 12];
        for &(k, pc, w) in &bins {
            c[pc] += w * mag[k] as f64;
        }
        let max = c.iter().cloned().fold(0.0, f64::max);
        if max > 1e-3 {
            c.iter().enumerate().for_each(|(i, v)| total[i] += v / max);
        }
    });
    total
}

fn pearson(a: &[f64; 12], b: impl Fn(usize) -> f64) -> f64 {
    let ma = a.iter().sum::<f64>() / 12.0;
    let mb = (0..12).map(&b).sum::<f64>() / 12.0;
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for (i, av) in a.iter().enumerate() {
        let (x, y) = (av - ma, b(i) - mb);
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da <= 0.0 || db <= 0.0 { 0.0 } else { num / (da * db).sqrt() }
}

/// Key from a chromagram ("Am", "F#"), `None` if nothing fits clearly.
pub fn key_from_chroma(c: &[f64; 12]) -> Option<&'static str> {
    let mut best = (f64::MIN, "");
    for tonic in 0..12 {
        let major = pearson(c, |i| KK_MAJOR[(i + 12 - tonic) % 12]);
        let minor = pearson(c, |i| KK_MINOR[(i + 12 - tonic) % 12]);
        if major > best.0 {
            best = (major, MAJOR_NAMES[tonic]);
        }
        if minor > best.0 {
            best = (minor, MINOR_NAMES[tonic]);
        }
    }
    (best.0 >= 0.3).then_some(best.1)
}

pub fn estimate_key(x: &[f32], rate: f64) -> Option<&'static str> {
    key_from_chroma(&chroma(x, rate))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::library::camelot;

    pub const RATE: f64 = 11025.0;

    /// Kick-like thumps (decaying low sine plus a noise click) at `bpm`, with off-beat hi-hats.
    pub fn beat(bpm: f64, secs: f64) -> Vec<f32> {
        let n = (secs * RATE) as usize;
        let period = RATE * 60.0 / bpm;
        let mut seed = 1u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        };
        (0..n)
            .map(|i| {
                let t = (i as f64 % period) / RATE;
                let kick = (2.0 * std::f64::consts::PI * 60.0 * t).sin() * (-t * 25.0).exp();
                let t2 = ((i as f64 + period / 2.0) % period) / RATE;
                let hat = noise() as f64 * (-t2 * 120.0).exp() * 0.3;
                (kick * 0.8 + hat) as f32
            })
            .collect()
    }

    /// Chords (each a list of MIDI notes) one after another, with a few harmonics.
    pub fn chords(chords: &[&[i32]], secs_each: f64) -> Vec<f32> {
        let per = (secs_each * RATE) as usize;
        let mut out = Vec::with_capacity(per * chords.len());
        for notes in chords {
            for i in 0..per {
                let t = i as f64 / RATE;
                let mut v = 0.0;
                for &m in *notes {
                    let f = 440.0 * 2f64.powf((m - 69) as f64 / 12.0);
                    for h in 1..=3 {
                        v += (2.0 * std::f64::consts::PI * f * h as f64 * t).sin() / h as f64;
                    }
                }
                out.push((v * 0.1) as f32);
            }
        }
        out
    }

    #[test]
    fn tempo_of_a_beat() {
        for bpm in [90.0, 124.0, 128.0, 140.0, 174.0] {
            let got = estimate_bpm(&beat(bpm, 40.0), RATE).unwrap_or_else(|| panic!("{bpm}: none"));
            assert!((got - bpm).abs() <= 0.6, "{bpm}: got {got}");
        }
    }

    /// A free-floating chord pad without beat against the same pad with a steady beat.
    #[test]
    fn a_steady_beat_is_more_danceable_than_a_pad() {
        let pad = chords(&[&[57, 60, 64], &[53, 57, 60], &[48, 52, 55], &[55, 59, 62]], 10.0);
        // Slow swells: loudness rises and falls over several seconds.
        let pad: Vec<f32> = pad
            .iter()
            .enumerate()
            .map(|(i, v)| v * (0.6 + 0.4 * (i as f64 / RATE * 0.37).sin() as f32 * (i as f64 / RATE * 0.11).cos() as f32))
            .collect();
        let beat = beat(124.0, 40.0);
        let score = |x: &[f32]| danceability(dfa(x, RATE), tempo(x, RATE).as_ref()).expect("value");
        let (p, b) = (score(&pad), score(&beat));
        assert!(b >= 60 && p <= 30 && b > p + 30, "beat {b}, pad {p}");
        assert!(dfa(&vec![0.0; (RATE * 30.0) as usize], RATE).is_none(), "silence");
    }

    #[test]
    fn danceability_scale() {
        let t = |bpm, pulse| Tempo { bpm, bass_pulse: pulse, high_pulse: pulse };
        assert_eq!(danceability(None, Some(&t(122.0, 0.8))), None);
        assert_eq!(danceability(Some(1.0), None), Some(0));
        assert_eq!(danceability(Some(3.0), Some(&t(122.0, 0.9))), Some(100));
        // Rock: medium pulse, a little faster.
        let rock = danceability(Some(1.4), Some(&t(150.0, 0.5))).unwrap();
        assert!((45..=70).contains(&rock), "{rock}");
        // The same pulse far from the dance tempo counts less.
        assert!(danceability(Some(1.4), Some(&t(70.0, 0.5))).unwrap() < rock);
    }

    #[test]
    fn silence_has_no_tempo_or_key() {
        let x = vec![0.0f32; (RATE * 30.0) as usize];
        assert_eq!(estimate_bpm(&x, RATE), None);
        assert_eq!(estimate_key(&x, RATE), None);
    }

    #[test]
    fn key_of_chord_progressions() {
        // A minor: Am – Dm – E – Am.
        let am = chords(&[&[57, 60, 64], &[50, 53, 57, 62], &[52, 56, 59, 64], &[57, 60, 64, 69]], 3.0);
        assert_eq!(estimate_key(&am, RATE), Some("Am"));
        // C major: C – F – G – C.
        let c = chords(&[&[48, 52, 55, 60], &[53, 57, 60], &[55, 59, 62, 67], &[48, 52, 55, 60]], 3.0);
        assert_eq!(estimate_key(&c, RATE), Some("C"));
        // F# minor: F#m – Bm – C# – F#m.
        let fsm = chords(&[&[54, 57, 61], &[59, 62, 66], &[61, 65, 68], &[54, 57, 61, 66]], 3.0);
        assert_eq!(estimate_key(&fsm, RATE), Some("F#m"));
    }

    #[test]
    fn key_names_are_on_the_wheel() {
        for n in MAJOR_NAMES.iter().chain(&MINOR_NAMES) {
            assert!(camelot::code(n).is_some(), "{n}");
        }
    }

    #[test]
    fn decimator_keeps_low_and_removes_high() {
        let rate = 44100.0;
        let tone = |f: f64| -> Vec<f32> { (0..44100).map(|i| (2.0 * std::f64::consts::PI * f * i as f64 / rate).sin() as f32).collect() };
        let rms = |v: &[f32]| (v[200..].iter().map(|x| x * x).sum::<f32>() / (v.len() - 200) as f32).sqrt();
        for (f, keep) in [(440.0, true), (9000.0, false)] {
            let mut d = Decimator::new(4);
            let mut out = Vec::new();
            d.push(&tone(f), &mut out);
            assert_eq!(out.len(), 11025);
            let r = rms(&out);
            assert!(if keep { r > 0.6 } else { r < 0.05 }, "{f} Hz: rms {r}");
        }
    }
}
