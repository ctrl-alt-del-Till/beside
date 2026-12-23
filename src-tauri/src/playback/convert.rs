//! Sample conversion between decoder and output: channel mapping, resampling, ReplayGain.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Async, FixedAsync, Indexing, Resampler, SincInterpolationParameters};
use serde::{Deserialize, Serialize};

/// Maps interleaved `input` with `ch_in` channels to `ch_out` channels.
pub fn map_channels(input: &[f32], ch_in: usize, ch_out: usize, out: &mut Vec<f32>) {
    out.clear();
    if ch_in == ch_out {
        out.extend_from_slice(input);
        return;
    }
    out.reserve(input.len() / ch_in * ch_out);
    for frame in input.chunks_exact(ch_in) {
        match (ch_in, ch_out) {
            // Mono to anything: same signal on the first two speakers.
            (1, _) => {
                for c in 0..ch_out {
                    out.push(if c < 2 { frame[0] } else { 0.0 });
                }
            }
            // Downmix to mono from front left/right.
            (_, 1) => out.push((frame[0] + frame[1]) * 0.5),
            _ => {
                for c in 0..ch_out {
                    out.push(frame.get(c).copied().unwrap_or(0.0));
                }
            }
        }
    }
}

/// Converts a whole track from its rate to the output rate, keeping the exact length
/// (`frames_in * ratio`) so tracks join without gaps or clicks.
pub struct RateConverter {
    resampler: Async<f32>,
    channels: usize,
    ratio: f64,
    pending: Vec<f32>,
    scratch: Vec<f32>,
    frames_in: u64,
    frames_out: u64,
    /// Leading output frames that are only filter delay.
    delay_left: usize,
}

impl RateConverter {
    const CHUNK: usize = 1024;

    pub fn new(rate_in: u32, rate_out: u32, channels: usize) -> Result<Self, String> {
        let ratio = rate_out as f64 / rate_in as f64;
        let params = SincInterpolationParameters::default();
        let resampler = Async::<f32>::new_sinc(ratio, 1.0, &params, Self::CHUNK, channels, FixedAsync::Input)
            .map_err(|e| e.to_string())?;
        let delay_left = resampler.output_delay();
        let scratch = vec![0.0; resampler.output_frames_max() * channels];
        Ok(Self { resampler, channels, ratio, pending: Vec::new(), scratch, frames_in: 0, frames_out: 0, delay_left })
    }

    /// Feeds input; appends whatever output is ready to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.frames_in += (input.len() / self.channels) as u64;
        self.pending.extend_from_slice(input);
        loop {
            let need = self.resampler.input_frames_next();
            if self.pending.len() / self.channels < need {
                break;
            }
            self.run_chunk(need, None, out);
            self.pending.drain(..need * self.channels);
        }
    }

    /// Flushes the remaining input and filter delay at the end of the track.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let expected = (self.frames_in as f64 * self.ratio).round() as u64;
        let mut partial = self.pending.len() / self.channels;
        while self.frames_out < expected {
            let need = self.resampler.input_frames_next();
            self.pending.resize(need * self.channels, 0.0);
            if self.run_chunk(need, Some(partial), out) == 0 {
                break;
            }
            partial = 0;
        }
        // Drop the overshoot so the track has exactly the expected length.
        let extra = self.frames_out.saturating_sub(expected) as usize * self.channels;
        out.truncate(out.len().saturating_sub(extra));
        self.frames_out = expected;
        self.pending.clear();
    }

    /// Returns the number of output frames produced (before delay trimming).
    fn run_chunk(&mut self, frames: usize, partial: Option<usize>, out: &mut Vec<f32>) -> usize {
        let input = InterleavedSlice::new(&self.pending[..frames * self.channels], self.channels, frames)
            .expect("input size");
        let cap = self.scratch.len() / self.channels;
        let mut output = InterleavedSlice::new_mut(&mut self.scratch, self.channels, cap).expect("output size");
        let indexing = Indexing { input_offset: 0, output_offset: 0, partial_len: partial, active_channels_mask: None };
        let Ok((_, produced)) = self.resampler.process_into_buffer(&input, &mut output, Some(&indexing)) else {
            return 0;
        };
        let skip = self.delay_left.min(produced);
        self.delay_left -= skip;
        out.extend_from_slice(&self.scratch[skip * self.channels..produced * self.channels]);
        self.frames_out += (produced - skip) as u64;
        produced
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReplayGainMode {
    Off,
    #[default]
    Track,
    Album,
}

impl ReplayGainMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Track => "track",
            Self::Album => "album",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(Self::Off),
            "track" => Some(Self::Track),
            "album" => Some(Self::Album),
            _ => None,
        }
    }
}

/// ReplayGain values from the tags, plus those BeSide measured itself (`library/loudness.rs`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ReplayGain {
    pub track_gain: Option<f64>,
    pub track_peak: Option<f64>,
    pub album_gain: Option<f64>,
    pub album_peak: Option<f64>,
    pub measured_track_gain: Option<f64>,
    pub measured_track_peak: Option<f64>,
    pub measured_album_gain: Option<f64>,
    pub measured_album_peak: Option<f64>,
}

/// How ReplayGain is applied: the mode, and whether BeSide's own measurement wins over the tags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayGainConfig {
    pub mode: ReplayGainMode,
    pub prefer_measured: bool,
}

/// The gain (dB) and peak to apply, and whether they come from BeSide's measurement. Gain and peak
/// always come from the same source. Order: the mode's value (tag, else measured; measured first
/// with `prefer_measured`), then the other mode's value the same way.
pub fn pick(rg: &ReplayGain, config: ReplayGainConfig) -> Option<(f64, Option<f64>, bool)> {
    let track_tag = rg.track_gain.map(|g| (g, rg.track_peak, false));
    let track_own = rg.measured_track_gain.map(|g| (g, rg.measured_track_peak, true));
    let album_tag = rg.album_gain.map(|g| (g, rg.album_peak, false));
    let album_own = rg.measured_album_gain.map(|g| (g, rg.measured_album_peak, true));
    type Choice = Option<(f64, Option<f64>, bool)>;
    let order = |tag: Choice, own: Choice| if config.prefer_measured { own.or(tag) } else { tag.or(own) };
    let (track, album) = (order(track_tag, track_own), order(album_tag, album_own));
    match config.mode {
        ReplayGainMode::Off => None,
        ReplayGainMode::Track => track.or(album),
        ReplayGainMode::Album => album.or(track),
    }
}

/// Linear gain factor; never amplifies the peak above full scale.
pub fn gain_factor(rg: &ReplayGain, config: ReplayGainConfig) -> f32 {
    let Some((gain, peak, _)) = pick(rg, config) else { return 1.0 };
    let mut factor = 10f64.powf(gain / 20.0);
    if let Some(peak) = peak.filter(|&p| p > 0.0) {
        factor = factor.min(1.0 / peak);
    }
    factor as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_mapping() {
        let mut out = Vec::new();
        map_channels(&[0.5, -0.5], 1, 2, &mut out);
        assert_eq!(out, vec![0.5, 0.5, -0.5, -0.5]);
        map_channels(&[1.0, 0.0, 0.2, 0.4], 2, 1, &mut out);
        assert_eq!(out, vec![0.5, 0.3]);
        map_channels(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 6, 2, &mut out);
        assert_eq!(out, vec![1.0, 2.0]);
        map_channels(&[1.0, 2.0], 2, 4, &mut out);
        assert_eq!(out, vec![1.0, 2.0, 0.0, 0.0]);
    }

    #[test]
    fn resampled_length_is_exact() {
        for (rate_in, rate_out, frames) in [(44_100, 48_000, 44_100), (96_000, 48_000, 12_345), (48_000, 44_100, 777)] {
            let mut conv = RateConverter::new(rate_in, rate_out, 2).unwrap();
            let input = vec![0.1f32; frames * 2];
            let mut out = Vec::new();
            // Feed in uneven pieces like a decoder would.
            for piece in input.chunks(4096 * 2 + 6) {
                conv.process(piece, &mut out);
            }
            conv.finish(&mut out);
            let expected = (frames as f64 * rate_out as f64 / rate_in as f64).round() as usize;
            assert_eq!(out.len(), expected * 2, "{rate_in} -> {rate_out}");
        }
    }

    #[test]
    fn resampled_dc_signal_keeps_level() {
        let mut conv = RateConverter::new(44_100, 48_000, 1).unwrap();
        let mut out = Vec::new();
        conv.process(&vec![0.5f32; 44_100], &mut out);
        conv.finish(&mut out);
        // Away from the edges the level must be unchanged (no delay offset, no gain).
        let mid = &out[10_000..30_000];
        assert!(mid.iter().all(|s| (s - 0.5).abs() < 0.01));
    }

    #[test]
    fn replaygain_factor() {
        let cfg = |mode| ReplayGainConfig { mode, prefer_measured: false };
        let rg = ReplayGain { track_gain: Some(-6.0), track_peak: Some(0.5), album_gain: Some(3.0), album_peak: Some(0.9), ..Default::default() };
        assert_eq!(gain_factor(&rg, cfg(ReplayGainMode::Off)), 1.0);
        assert!((gain_factor(&rg, cfg(ReplayGainMode::Track)) - 0.501).abs() < 0.001);
        // +3 dB would push the 0.9 peak over full scale: limited to 1/0.9.
        assert!((gain_factor(&rg, cfg(ReplayGainMode::Album)) - 1.0 / 0.9).abs() < 0.001);
        let only_album = ReplayGain { album_gain: Some(-6.0), ..Default::default() };
        assert!((gain_factor(&only_album, cfg(ReplayGainMode::Track)) - 0.501).abs() < 0.001);
        assert_eq!(gain_factor(&ReplayGain::default(), cfg(ReplayGainMode::Album)), 1.0);
    }

    #[test]
    fn tags_first_measurement_fills_in() {
        let cfg = |mode, prefer_measured| ReplayGainConfig { mode, prefer_measured };
        let rg = ReplayGain {
            track_gain: Some(-6.0),
            track_peak: Some(0.5),
            measured_track_gain: Some(-8.0),
            measured_track_peak: Some(0.9),
            measured_album_gain: Some(-7.0),
            measured_album_peak: Some(0.95),
            ..Default::default()
        };
        assert_eq!(pick(&rg, cfg(ReplayGainMode::Track, false)), Some((-6.0, Some(0.5), false)));
        assert_eq!(pick(&rg, cfg(ReplayGainMode::Track, true)), Some((-8.0, Some(0.9), true)));
        // No album value in the tags: the measured album value comes before the tag's track value.
        assert_eq!(pick(&rg, cfg(ReplayGainMode::Album, false)), Some((-7.0, Some(0.95), true)));
        let tags_only = ReplayGain { track_gain: Some(-6.0), ..Default::default() };
        assert_eq!(pick(&tags_only, cfg(ReplayGainMode::Track, true)), Some((-6.0, None, false)));
        assert_eq!(pick(&rg, cfg(ReplayGainMode::Off, true)), None);
    }
}
