//! 10-band graphic equalizer: one peaking filter (RBJ biquad) per octave band, plus a preamp.
//! Below it an optional headphone correction (AutoEq): parametric peaking and shelf filters.
//! The automatic preamp takes off the highest point of the combined curve, so nothing clips.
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
/// Filters of a headphone correction (AutoEq profiles have about 10).
pub const MAX_CORRECTION_FILTERS: usize = 20;
const MAX_FILTERS: usize = 10 + MAX_CORRECTION_FILTERS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterKind {
    /// Peaking ("PK").
    Peak,
    /// Low shelf ("LSC").
    LowShelf,
    /// High shelf ("HSC").
    HighShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub kind: FilterKind,
    pub freq: f32,
    pub gain_db: f32,
    pub q: f32,
}

/// Correction of a headphone's frequency response (AutoEq parametric profile).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Correction {
    pub enabled: bool,
    /// Headphone model, e.g. "Sennheiser HD 600".
    pub name: String,
    /// Who measured it (e.g. "oratory1990"), shown as the source.
    pub source: String,
    /// Path of the profile in the AutoEq results (to switch measurements later).
    pub path: String,
    /// Preamp of the profile in dB: used when the automatic preamp is off.
    pub preamp_db: f32,
    pub filters: Vec<Filter>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EqSettings {
    pub enabled: bool,
    /// Preamp in dB (−12 … +12), on top of the automatic one.
    pub preamp_db: f32,
    /// Lowers the level by the highest point of the curve, so boosting does not clip.
    pub auto_preamp: bool,
    pub gains_db: [f32; 10],
    pub correction: Option<Correction>,
}

impl Default for EqSettings {
    fn default() -> Self {
        Self { enabled: false, preamp_db: 0.0, auto_preamp: true, gains_db: [0.0; 10], correction: None }
    }
}

impl EqSettings {
    /// Clamped to the allowed ranges (values come from the UI, the settings table and downloads).
    pub fn sanitized(mut self) -> Self {
        fn clamp(v: f32) -> f32 {
            if v.is_finite() { v.clamp(-MAX_GAIN_DB, MAX_GAIN_DB) } else { 0.0 }
        }
        self.preamp_db = clamp(self.preamp_db);
        self.gains_db = self.gains_db.map(clamp);
        if let Some(c) = &mut self.correction {
            c.preamp_db = if c.preamp_db.is_finite() { c.preamp_db.clamp(-30.0, 10.0) } else { 0.0 };
            c.filters.retain(|f| f.freq.is_finite() && f.gain_db.is_finite() && f.q.is_finite());
            c.filters.truncate(MAX_CORRECTION_FILTERS);
            for f in &mut c.filters {
                f.freq = f.freq.clamp(10.0, 24_000.0);
                f.gain_db = f.gain_db.clamp(-20.0, 20.0);
                f.q = f.q.clamp(0.1, 20.0);
            }
        }
        self
    }

    fn correction_on(&self) -> Option<&Correction> {
        self.correction.as_ref().filter(|c| c.enabled && !c.filters.is_empty())
    }

    /// Something changes the sound (the bands or the headphone correction).
    pub fn is_active(&self) -> bool {
        self.enabled || self.correction_on().is_some()
    }

    /// All filters that apply, bands first.
    fn filters(&self) -> Vec<Filter> {
        let mut out = Vec::new();
        if self.enabled {
            for (&freq, &gain_db) in BANDS.iter().zip(&self.gains_db) {
                if gain_db.abs() >= 0.05 {
                    out.push(Filter { kind: FilterKind::Peak, freq, gain_db, q: Q });
                }
            }
        }
        if let Some(c) = self.correction_on() {
            out.extend(c.filters.iter().copied().filter(|f| f.gain_db.abs() >= 0.05));
        }
        out
    }

    /// Total preamp in dB at `sample_rate`: the own one, minus the highest point of the curve
    /// (automatic) or minus the profile's own preamp (automatic off).
    pub fn effective_preamp_db(&self, sample_rate: u32) -> f32 {
        let own = if self.enabled { self.preamp_db } else { 0.0 };
        if self.auto_preamp {
            own - peak_db(&self.filters(), sample_rate.max(1) as f32).max(0.0)
        } else {
            own + self.correction_on().map_or(0.0, |c| c.preamp_db)
        }
    }
}

/// Highest level of the filters' combined response between 20 Hz and 20 kHz, in dB.
fn peak_db(filters: &[Filter], rate: f32) -> f32 {
    if filters.is_empty() {
        return 0.0;
    }
    let coeffs: Vec<Coeffs> = filters.iter().filter(|f| f.freq < rate * 0.45).map(|f| Coeffs::of(f, rate)).collect();
    let top = 20_000f32.min(rate * 0.49);
    (0..=400)
        .map(|i| 20.0 * (top / 20.0).powf(i as f32 / 400.0))
        .map(|f| coeffs.iter().map(|c| c.magnitude_db(f, rate)).sum::<f32>())
        .fold(f32::MIN, f32::max)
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
    /// Filter coefficients (Audio EQ Cookbook, R. Bristow-Johnson; shelves with Q as AutoEq uses it).
    pub fn of(f: &Filter, sample_rate: f32) -> Self {
        let a = 10f32.powf(f.gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * f.freq / sample_rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * f.q);
        let (b0, b1, b2, a0, a1, a2) = match f.kind {
            FilterKind::Peak => (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a),
            FilterKind::LowShelf => {
                let k = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + k),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - k),
                    (a + 1.0) + (a - 1.0) * cos + k,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - k,
                )
            }
            FilterKind::HighShelf => {
                let k = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + k),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - k),
                    (a + 1.0) - (a - 1.0) * cos + k,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - k,
                )
            }
        };
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    /// Level of the filter at `freq`, in dB.
    fn magnitude_db(&self, freq: f32, sample_rate: f32) -> f32 {
        let w = 2.0 * std::f64::consts::PI * freq as f64 / sample_rate as f64;
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let (b0, b1, b2, a1, a2) = (self.b0 as f64, self.b1 as f64, self.b2 as f64, self.a1 as f64, self.a2 as f64);
        let num = (b0 + b1 * c1 + b2 * c2).powi(2) + (b1 * s1 + b2 * s2).powi(2);
        let den = (1.0 + a1 * c1 + a2 * c2).powi(2) + (a1 * s1 + a2 * s2).powi(2);
        (10.0 * (num / den).log10()) as f32
    }
}

/// What the device callback needs: plain data, no allocation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqParams {
    pub active: bool,
    /// Linear preamp.
    pub gain: f32,
    /// Filters that do something (gain ≠ 0 and below Nyquist); the first `count` are used.
    pub coeffs: [Coeffs; MAX_FILTERS],
    pub count: usize,
}

impl EqParams {
    pub const OFF: Self =
        Self { active: false, gain: 1.0, coeffs: [Coeffs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }; MAX_FILTERS], count: 0 };

    pub fn new(s: &EqSettings, sample_rate: u32) -> Self {
        if !s.is_active() {
            return Self::OFF;
        }
        let rate = sample_rate.max(1) as f32;
        let mut p = Self { active: true, gain: 10f32.powf(s.effective_preamp_db(sample_rate) / 20.0), ..Self::OFF };
        for f in s.filters().iter().filter(|f| f.freq < rate * 0.45).take(MAX_FILTERS) {
            p.coeffs[p.count] = Coeffs::of(f, rate);
            p.count += 1;
        }
        p
    }
}

/// Runs in the device callback: filter state per channel and band.
pub struct EqProcessor {
    params: EqParams,
    /// (z1, z2) of the transposed direct form II.
    state: [[(f32, f32); MAX_FILTERS]; MAX_CHANNELS],
}

impl EqProcessor {
    pub fn new(params: EqParams) -> Self {
        Self { params, state: [[(0.0, 0.0); MAX_FILTERS]; MAX_CHANNELS] }
    }

    pub fn set(&mut self, params: EqParams) {
        // Different bands now sit in the slots: start them from silence instead of foreign state.
        if params.count != self.params.count || !params.active {
            self.state = [[(0.0, 0.0); MAX_FILTERS]; MAX_CHANNELS];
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
        // The 31 Hz band's peak, a little lower where neighbours pull down: about −8 dB.
        assert!((s.effective_preamp_db(48_000) + 8.0).abs() < 0.3, "{}", s.effective_preamp_db(48_000));
        assert!((response_db(&s, 1_000.0) + 8.0).abs() < 0.4);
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

    fn hd600() -> Correction {
        // AutoEq, oratory1990, Sennheiser HD 600 (ParametricEQ.txt).
        let f = |kind, freq, gain_db, q| Filter { kind, freq, gain_db, q };
        use FilterKind::*;
        Correction {
            enabled: true,
            name: "Sennheiser HD 600".into(),
            source: "oratory1990".into(),
            path: String::new(),
            preamp_db: -6.3,
            filters: vec![
                f(LowShelf, 105.0, 6.5, 0.70),
                f(Peak, 125.0, -2.7, 0.55),
                f(Peak, 8445.0, 3.3, 1.61),
                f(Peak, 522.0, 0.7, 1.02),
                f(Peak, 1298.0, -1.2, 2.14),
                f(HighShelf, 10000.0, -3.1, 0.70),
                f(Peak, 3158.0, -1.8, 3.67),
                f(Peak, 2166.0, 0.9, 3.32),
                f(Peak, 6639.0, 2.2, 5.82),
                f(Peak, 5433.0, -1.2, 5.70),
            ],
        }
    }

    #[test]
    fn shelves_lift_their_side_only() {
        let shelf = |kind| EqSettings {
            auto_preamp: false,
            correction: Some(Correction { enabled: true, filters: vec![Filter { kind, freq: 1000.0, gain_db: 6.0, q: 0.7 }], ..Default::default() }),
            ..Default::default()
        };
        let low = shelf(FilterKind::LowShelf);
        assert!((response_db(&low, 50.0) - 6.0).abs() < 0.3);
        assert!(response_db(&low, 15_000.0).abs() < 0.3);
        let high = shelf(FilterKind::HighShelf);
        assert!((response_db(&high, 15_000.0) - 6.0).abs() < 0.4);
        assert!(response_db(&high, 50.0).abs() < 0.3);
    }

    #[test]
    fn headphone_correction_works_without_the_bands_and_never_clips() {
        let s = EqSettings { correction: Some(hd600()), ..Default::default() };
        assert!(s.is_active());
        let p = EqParams::new(&s, 44_100);
        assert_eq!(p.count, 10);
        // AutoEq's own preamp for this profile is −6.3 dB; the computed peak lands close to it.
        let pre = s.effective_preamp_db(44_100);
        assert!((pre + 6.3).abs() < 0.8, "{pre}");
        // Switched off: nothing happens.
        let mut off = s.clone();
        off.correction.as_mut().unwrap().enabled = false;
        assert!(!off.is_active());
        assert_eq!(EqParams::new(&off, 44_100).count, 0);
    }

    #[test]
    fn correction_values_are_sanitised() {
        let mut c = hd600();
        c.filters.push(Filter { kind: FilterKind::Peak, freq: f32::NAN, gain_db: 1.0, q: 1.0 });
        c.filters.push(Filter { kind: FilterKind::Peak, freq: 100.0, gain_db: 90.0, q: 0.0 });
        let s = EqSettings { correction: Some(c), ..Default::default() }.sanitized();
        let f = &s.correction.as_ref().unwrap().filters;
        assert_eq!(f.len(), 11);
        assert_eq!((f[10].gain_db, f[10].q), (20.0, 0.1));
    }
}
