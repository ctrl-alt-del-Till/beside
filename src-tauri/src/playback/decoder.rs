//! Decodes one audio file into interleaved f32 at the file's own rate: symphonia for PCM and
//! compressed formats, our own reader for DSD (converted to PCM, see `dsd`).

use std::fs::File;
use std::path::Path;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};

pub struct TrackDecoder {
    inner: Inner,
    pub sample_rate: u32,
    pub channels: usize,
}

enum Inner {
    Symphonia(Box<SymphoniaDecoder>),
    Dsd(Box<super::dsd::DsdDecoder>),
    Dop(Box<super::dsd::DopDecoder>),
}

impl TrackDecoder {
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::open_with(path, false)
    }

    /// With `dop`, DSD files come out as DoP frames (see `dsd::DopDecoder`) instead of PCM.
    pub fn open_with(path: &Path, dop: bool) -> Result<Self, String> {
        let inner = if super::dsd::is_dsd_path(path) {
            if dop {
                Inner::Dop(Box::new(super::dsd::DopDecoder::open(path)?))
            } else {
                Inner::Dsd(Box::new(super::dsd::DsdDecoder::open(path)?))
            }
        } else {
            Inner::Symphonia(Box::new(SymphoniaDecoder::open(path)?))
        };
        let mut d = Self { inner, sample_rate: 0, channels: 0 };
        d.sync_format();
        Ok(d)
    }

    fn sync_format(&mut self) {
        (self.sample_rate, self.channels) = match &self.inner {
            Inner::Symphonia(d) => (d.sample_rate, d.channels),
            Inner::Dsd(d) => (d.sample_rate, d.channels),
            Inner::Dop(d) => (d.sample_rate, d.channels),
        };
    }

    /// Decodes the next piece into `out` (interleaved, `self.channels` wide).
    /// Returns `false` at the end of the stream.
    pub fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let more = match &mut self.inner {
            Inner::Symphonia(d) => d.next_chunk(out)?,
            Inner::Dsd(d) => d.next_chunk(out)?,
            Inner::Dop(d) => d.next_chunk(out)?,
        };
        self.sync_format();
        Ok(more)
    }

    /// Seeks to `ms` and returns the position actually reached in ms.
    pub fn seek(&mut self, ms: u64) -> Result<u64, String> {
        match &mut self.inner {
            Inner::Symphonia(d) => d.seek(ms),
            Inner::Dsd(d) => d.seek(ms),
            Inner::Dop(d) => d.seek(ms),
        }
    }
}

struct SymphoniaDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    sample_rate: u32,
    channels: usize,
    /// Frames to drop after an accurate seek landed before the target.
    skip_frames: usize,
}

impl SymphoniaDecoder {
    fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| format!("{}: no audio track", path.display()))?;
        let Some(CodecParameters::Audio(params)) = &track.codec_params else {
            return Err(format!("{}: no audio codec parameters", path.display()));
        };
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let sample_rate = params.sample_rate.ok_or("unknown sample rate")?;
        let channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(2).max(1);
        Ok(Self {
            track_id: track.id,
            time_base: track.time_base,
            format,
            decoder,
            sample_rate,
            channels,
            skip_frames: 0,
        })
    }

    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(false),
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
                Err(e) => return Err(e.to_string()),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(buf) => {
                    // Channel count may differ from the container's claim; trust the decoder.
                    self.channels = buf.spec().channels().count().max(1);
                    self.sample_rate = buf.spec().rate();
                    buf.copy_to_vec_interleaved(out);
                    if self.skip_frames > 0 {
                        let drop = (self.skip_frames * self.channels).min(out.len());
                        out.drain(..drop);
                        self.skip_frames -= drop / self.channels;
                    }
                    if !out.is_empty() {
                        return Ok(true);
                    }
                }
                // Corrupt packet: skip it rather than stopping playback.
                Err(Error::DecodeError(_)) => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    fn seek(&mut self, ms: u64) -> Result<u64, String> {
        let to = SeekTo::Time { time: Time::from_millis_u64(ms), track_id: Some(self.track_id) };
        let seeked = self.format.seek(SeekMode::Accurate, to).map_err(|e| e.to_string())?;
        self.decoder.reset();
        let (Some(tb), true) = (self.time_base, seeked.required_ts.get() >= seeked.actual_ts.get()) else {
            self.skip_frames = 0;
            return Ok(ms);
        };
        let actual = tb.calc_time_saturating(seeked.actual_ts).as_secs_f64();
        let required = tb.calc_time_saturating(seeked.required_ts).as_secs_f64();
        self.skip_frames = ((required - actual).max(0.0) * self.sample_rate as f64).round() as usize;
        Ok((required * 1000.0).round() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a stereo 16-bit PCM WAV with a ramp so positions are recognisable.
    fn write_wav(path: &Path, rate: u32, frames: usize) {
        let data_len = (frames * 4) as u32;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 4).to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let v = ((i % 1000) as i16) * 10;
            b.extend_from_slice(&v.to_le_bytes());
            b.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    }

    fn decode_all(dec: &mut TrackDecoder) -> usize {
        let mut buf = Vec::new();
        let mut samples = 0;
        while dec.next_chunk(&mut buf).unwrap() {
            samples += buf.len();
        }
        samples / dec.channels
    }

    #[test]
    fn decodes_every_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        write_wav(&path, 44_100, 100_000);
        let mut dec = TrackDecoder::open(&path).unwrap();
        assert_eq!((dec.sample_rate, dec.channels), (44_100, 2));
        assert_eq!(decode_all(&mut dec), 100_000);
    }

    #[test]
    fn seek_skips_to_the_exact_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.wav");
        write_wav(&path, 8_000, 16_000);
        let mut dec = TrackDecoder::open(&path).unwrap();
        let reached = dec.seek(1_000).unwrap();
        assert_eq!(reached, 1_000);
        assert_eq!(decode_all(&mut dec), 8_000);
    }

    /// Real-file check: `MUSIKPLAYER_TEST_FILE=<path> cargo test -- --ignored decode_real_file --nocapture`
    #[test]
    #[ignore]
    fn decode_real_file() {
        let path = std::env::var("MUSIKPLAYER_TEST_FILE").expect("set MUSIKPLAYER_TEST_FILE");
        let started = std::time::Instant::now();
        let mut dec = TrackDecoder::open(Path::new(&path)).unwrap();
        let frames = decode_all(&mut dec);
        println!(
            "{} Hz, {} ch, {:.1} s audio decoded in {} ms",
            dec.sample_rate,
            dec.channels,
            frames as f64 / dec.sample_rate as f64,
            started.elapsed().as_millis()
        );
        assert!(frames > 0);
    }
}
