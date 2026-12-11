//! 10-band graphic equalizer: one peaking filter (RBJ biquad) per octave band, plus a preamp.
//!
//! The engine thread turns `EqSettings` into `EqParams` for the output's sample rate and sends
//! them through a lock-free ring buffer; the device callback applies the newest ones, so a slider
//! change is heard at once (not after the half second of buffered audio).

use serde::{Deserialize, Serialize};

/// Centre frequencies in Hz.
pub const BANDS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0];
/// Largest boost or cut per band, in dB.
pub const MAX_GAIN_DB: f32 = 12.0;
/// One octave per band.
const Q: f32 = std::f32::consts::SQRT_2;
/// Filter state is kept for at most this many channels; more are passed through unchanged.
pub const MAX_CHANNELS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EqSettings {
    pub enabled: bool,
    /// Preamp in dB (−12 … +12), on top of the automatic one.
    pub preamp_db: f32,
    /// Lowers the level by the largest boost, so boosting does not clip.
    pub auto_preamp: bool,
    pub gains_db: [f32; 10],
}

impl Default for EqSettings {
    fn default() -> Self {
        Self { enabled: false, preamp_db: 0.0, auto_preamp: true, gains_db: [0.0; 10] }
    }
}

impl EqSettings {
    /// Clamped to the allowed ranges (values come from the UI and the settings table).
    pub fn sanitized(mut self) -> Self {
        fn clamp(v: f32) -> f32 {
            if v.is_finite() { v.clamp(-MAX_GAIN_DB, MAX_GAIN_DB) } else { 0.0 }
        }
        self.preamp_db = clamp(self.preamp_db);
        self.gains_db = self.gains_db.map(clamp);
        self
    }

    /// Total preamp in dB, including the automatic headroom.
    pub fn effective_preamp_db(&self) -> f32 {
        let headroom = if self.auto_preamp { self.gains_db.iter().copied().fold(0.0f32, f32::max) } else { 0.0 };
        self.preamp_db - headroom
    }
}

/// Normalised biquad coefficients (a0 = 1).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Coeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Coeffs {
    /// Peaking filter (Audio EQ Cookbook, R. Bristow-Johnson).
    pub fn peaking(freq: f32, gain_db: f32, sample_rate: f32) -> Self {
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * freq / sample_rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * Q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }
}

/// What the device callback needs: plain data, no allocation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqParams {
    pub active: bool,
    /// Linear preamp.
    pub gain: f32,
    /// Bands that do something (gain ≠ 0 and below Nyquist); the first `count` are used.
    pub coeffs: [Coeffs; 10],
    pub count: usize,
}

impl EqParams {
    pub const OFF: Self = Self { active: false, gain: 1.0, coeffs: [Coeffs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }; 10], count: 0 };

    pub fn new(s: &EqSettings, sample_rate: u32) -> Self {
        if !s.enabled {
            return Self::OFF;
        }
        let rate = sample_rate.max(1) as f32;
        let mut p = Self { active: true, gain: 10f32.powf(s.effective_preamp_db() / 20.0), ..Self::OFF };
        for (&freq, &gain) in BANDS.iter().zip(&s.gains_db) {
            if gain.abs() < 0.05 || freq >= rate * 0.45 {
                continue;
            }
            p.coeffs[p.count] = Coeffs::peaking(freq, gain, rate);
            p.count += 1;
        }
        p
    }
}

/// Runs in the device callback: filter state per channel and band.
pub struct EqProcessor {
    params: EqParams,
    /// (z1, z2) of the transposed direct form II.
    state: [[(f32, f32); 10]; MAX_CHANNELS],
}

impl EqProcessor {
    pub fn new(params: EqParams) -> Self {
        Self { params, state: [[(0.0, 0.0); 10]; MAX_CHANNELS] }
    }

    pub fn set(&mut self, params: EqParams) {
        // Different bands now sit in the slots: start them from silence instead of foreign state.
        if params.count != self.params.count || !params.active {
            self.state = [[(0.0, 0.0); 10]; MAX_CHANNELS];
        }
        self.params = params;
    }

    pub fn active(&self) -> bool {
        self.params.active
    }

    /// One sample of channel `ch`.
    #[inline]
    pub fn process(&mut self, ch: usize, x: f32) -> f32 {
        let p = &self.params;
        if !p.active || ch >= MAX_CHANNELS {
            return x;
        }
        let mut y = x * p.gain;
        let state = &mut self.state[ch];
        for (c, z) in p.coeffs[..p.count].iter().zip(state.iter_mut()) {
            let out = c.b0 * y + z.0;
            z.0 = c.b1 * y - c.a1 * out + z.1;
            z.1 = c.b2 * y - c.a2 * out;
            // Avoid denormals in long silences (they are slow on some CPUs).
            if z.0.abs() < 1e-20 {
                z.0 = 0.0;
            }
            if z.1.abs() < 1e-20 {
                z.1 = 0.0;
            }
            y = out;
        }
        y.clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Level of a sine at `freq` after the equalizer, in dB.
    fn response_db(s: &EqSettings, freq: f32) -> f32 {
        let rate = 48_000;
        let mut eq = EqProcessor::new(EqParams::new(s, rate));
        let n = rate as usize;
        // RMS over the second half (the filters have settled; peaks are unreliable near Nyquist).
        let (mut sum_in, mut sum_out) = (0.0f64, 0.0f64);
        for i in 0..n {
            let x = 0.1 * (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin();
            let y = eq.process(0, x);
            if i > n / 2 {
                sum_in += (x as f64).powi(2);
                sum_out += (y as f64).powi(2);
            }
        }
        (10.0 * (sum_out / sum_in).log10()) as f32
    }

    #[test]
    fn flat_or_off_passes_through() {
        let off = EqSettings::default();
        assert!(response_db(&off, 1_000.0).abs() < 0.01);
        let flat = EqSettings { enabled: true, ..Default::default() };
        assert!(response_db(&flat, 1_000.0).abs() < 0.01);
    }

    #[test]
    fn band_boost_hits_its_frequency_only() {
        let mut gains = [0.0; 10];
        gains[5] = 6.0; // 1 kHz
        let s = EqSettings { enabled: true, auto_preamp: false, gains_db: gains, ..Default::default() };
        assert!((response_db(&s, 1_000.0) - 6.0).abs() < 0.3);
        assert!(response_db(&s, 62.0).abs() < 0.3);
        assert!(response_db(&s, 16_000.0).abs() < 0.5);
    }

    #[test]
    fn auto_preamp_takes_off_the_largest_boost() {
        let mut gains = [0.0; 10];
        gains[0] = 9.0;
        gains[9] = -4.0;
        let s = EqSettings { enabled: true, preamp_db: 1.0, gains_db: gains, ..Default::default() };
        assert_eq!(s.effective_preamp_db(), -8.0);
        assert!((response_db(&s, 1_000.0) + 8.0).abs() < 0.3);
    }

    #[test]
    fn values_are_clamped_and_high_bands_skipped_at_low_rates() {
        let s = EqSettings { enabled: true, preamp_db: 40.0, gains_db: [f32::NAN, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 5.0], ..Default::default() }.sanitized();
        assert_eq!(s.preamp_db, 12.0);
        assert_eq!(s.gains_db[0], 0.0);
        assert_eq!(s.gains_db[1], 12.0);
        // 16 kHz is above 0.45 × 32 kHz.
        assert_eq!(EqParams::new(&s, 32_000).count, 1);
        assert_eq!(EqParams::new(&s, 48_000).count, 2);
    }
}
