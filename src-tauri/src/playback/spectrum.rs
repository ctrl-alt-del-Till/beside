//! Spectrum analyser for the player bar: FFT over the samples the device is playing, folded into
//! logarithmic bands (50 Hz – 16 kHz) with a +3 dB/octave tilt so music looks level, and a falling
//! release like an LED meter.

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

pub const BANDS: usize = 24;
const SIZE: usize = 2048;
const F_LOW: f64 = 50.0;
const F_HIGH: f64 = 16_000.0;
/// Shown range in dB below full scale (after the tilt).
const RANGE_DB: f64 = 60.0;
/// Release per frame (fraction of the full height).
const FALL: f32 = 0.05;

pub struct Spectrum {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    /// Last `SIZE` mono samples, oldest first.
    history: Vec<f32>,
    buf: Vec<Complex<f32>>,
    /// Bin range and tilt (dB) per band.
    bands: Vec<(usize, usize, f64)>,
    levels: [f32; BANDS],
}

impl Spectrum {
    pub fn new(sample_rate: u32) -> Self {
        let bin_hz = sample_rate as f64 / SIZE as f64;
        let top = F_HIGH.min(sample_rate as f64 / 2.0 * 0.95);
        let edge = |i: usize| F_LOW * (top / F_LOW).powf(i as f64 / BANDS as f64);
        let mut bands = Vec::with_capacity(BANDS);
        for i in 0..BANDS {
            let (lo, hi) = (edge(i), edge(i + 1));
            let a = ((lo / bin_hz).round() as usize).max(1);
            let b = ((hi / bin_hz).round() as usize).max(a + 1).min(SIZE / 2);
            let centre = (lo * hi).sqrt();
            bands.push((a.min(b - 1), b, 3.0 * (centre / 1000.0).log2()));
        }
        Spectrum {
            fft: FftPlanner::new().plan_fft_forward(SIZE),
            window: (0..SIZE).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / SIZE as f64).cos()) as f32).collect(),
            history: vec![0.0; SIZE],
            buf: vec![Complex::new(0.0, 0.0); SIZE],
            bands,
            levels: [0.0; BANDS],
        }
    }

    /// Appends mono samples (only the newest `SIZE` are kept).
    pub fn push(&mut self, samples: &[f32]) {
        if samples.len() >= SIZE {
            self.history.copy_from_slice(&samples[samples.len() - SIZE..]);
        } else {
            self.history.drain(..samples.len());
            self.history.extend_from_slice(samples);
        }
    }

    pub fn clear(&mut self) {
        self.history.fill(0.0);
        self.levels = [0.0; BANDS];
    }

    /// Band levels 0–255 for the current window.
    pub fn frame(&mut self) -> Vec<u8> {
        for ((b, s), w) in self.buf.iter_mut().zip(&self.history).zip(&self.window) {
            *b = Complex::new(s * w, 0.0);
        }
        self.fft.process(&mut self.buf);
        // A full-scale sine gives |X| = SIZE / 4 with a Hann window.
        let full = SIZE as f64 / 4.0;
        for (level, &(a, b, tilt)) in self.levels.iter_mut().zip(&self.bands) {
            let peak = self.buf[a..b].iter().map(|c| c.norm()).fold(0.0f32, f32::max) as f64;
            let db = 20.0 * (peak / full).max(1e-9).log10() + tilt;
            let target = ((db + RANGE_DB) / RANGE_DB).clamp(0.0, 1.0) as f32;
            *level = if target > *level { target } else { (*level - FALL).max(target) };
        }
        self.levels.iter().map(|l| (l * 255.0).round() as u8).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, rate: u32, amp: f32) -> Vec<f32> {
        (0..SIZE).map(|i| amp * (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin() as f32).collect()
    }

    fn loudest(levels: &[u8]) -> usize {
        levels.iter().enumerate().max_by_key(|(_, v)| **v).map(|(i, _)| i).unwrap()
    }

    #[test]
    fn a_tone_lights_its_band() {
        let mut s = Spectrum::new(48_000);
        let mut prev = None;
        for f in [80.0, 440.0, 1000.0, 5000.0, 12_000.0] {
            s.clear();
            s.push(&sine(f, 48_000, 0.5));
            let levels = s.frame();
            let band = loudest(&levels);
            let (a, b, _) = s.bands[band];
            let bin_hz = 48_000.0 / SIZE as f64;
            assert!(f >= (a as f64 - 1.0) * bin_hz && f <= (b as f64 + 1.0) * bin_hz, "{f} Hz in band {band}");
            assert!(levels[band] > 150, "{f} Hz: {}", levels[band]);
            if let Some(p) = prev {
                assert!(band > p, "bands rise with frequency");
            }
            prev = Some(band);
        }
    }

    #[test]
    fn silence_is_dark_and_bars_fall() {
        let mut s = Spectrum::new(44_100);
        assert!(s.frame().iter().all(|v| *v == 0));
        s.push(&sine(1000.0, 44_100, 0.8));
        let high = s.frame();
        s.push(&vec![0.0; SIZE]);
        let after = s.frame();
        let band = loudest(&high);
        assert!(after[band] < high[band] && after[band] > 0, "falls gradually");
        for _ in 0..30 {
            s.frame();
        }
        assert!(s.frame().iter().all(|v| *v == 0));
    }

    #[test]
    fn every_band_has_bins() {
        for rate in [44_100, 48_000, 96_000, 192_000] {
            let s = Spectrum::new(rate);
            assert!(s.bands.iter().all(|(a, b, _)| a < b && *b <= SIZE / 2), "{rate}");
        }
    }
}
