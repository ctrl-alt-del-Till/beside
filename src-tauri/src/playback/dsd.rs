//! DSD files (DSF and DSDIFF/DFF): a reader for the raw 1-bit streams and a converter to PCM.
//!
//! The reader yields DSD bytes per channel, MSB first in time order (as DoP needs them later).
//! The converter filters and decimates them: first by 8 with byte lookup tables (a FIR over the
//! 1-bit stream costs one table lookup per byte and tap group), then in halving FIR stages down to
//! 88.2 kHz (DSD64) or 176.4 kHz (DSD128 and up). SACD's 0 dB is 50 % modulation, so the result is
//! raised by 6 dB and limited to full scale.

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// DSD64 rate (64 × 44.1 kHz).
pub const DSD64: u32 = 2_822_400;
/// Bytes per channel read per chunk.
const CHUNK_BYTES: usize = 4096;
/// SACD reference level: 0 dB = 50 % modulation.
const GAIN: f32 = 2.0;

pub fn is_dsd_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "dsf" | "dff"))
}

/// PCM rate a DSD rate is converted to.
pub fn pcm_rate(dsd_rate: u32) -> u32 {
    if dsd_rate <= DSD64 { 88_200 } else { 176_400 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// DSF: blocks of `block` bytes per channel, one after the other; LSB first if `lsb_first`.
    Blocks { block: usize, lsb_first: bool },
    /// DFF: one byte per channel in turn, MSB first.
    Interleaved,
}

/// Raw DSD reader.
pub struct DsdReader {
    file: BufReader<Box<dyn symphonia::core::io::MediaSource>>,
    pub channels: usize,
    pub dsd_rate: u32,
    /// Bytes per channel with audio (the last DSF block is padded).
    pub bytes_per_channel: u64,
    data_start: u64,
    layout: Layout,
    /// Bytes per channel already delivered.
    pos: u64,
}

fn read_u32_le(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
fn read_u64_le(r: &mut impl Read) -> std::io::Result<u64> {
    let mut b = [0; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}
fn read_u16_be(r: &mut impl Read) -> std::io::Result<u16> {
    let mut b = [0; 2];
    r.read_exact(&mut b)?;
    Ok(u16::from_be_bytes(b))
}
fn read_u32_be(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}
fn read_u64_be(r: &mut impl Read) -> std::io::Result<u64> {
    let mut b = [0; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_be_bytes(b))
}
fn read_id(r: &mut impl Read) -> std::io::Result<[u8; 4]> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(b)
}

impl DsdReader {
    pub fn open(path: &Path) -> Result<Self, String> {
        let err = |e: std::io::Error| format!("{}: {e}", path.display());
        let mut f = BufReader::new(super::open_media(path)?);
        let id = read_id(&mut f).map_err(err)?;
        let r = match &id {
            b"DSD " => Self::open_dsf(f),
            b"FRM8" => Self::open_dff(f),
            _ => Err(std::io::Error::other("not a DSF or DFF file")),
        };
        r.map_err(err)
    }

    fn open_dsf(mut f: BufReader<Box<dyn symphonia::core::io::MediaSource>>) -> std::io::Result<Self> {
        // "DSD " chunk: size (28), file size, metadata pointer.
        let _size = read_u64_le(&mut f)?;
        let _file_size = read_u64_le(&mut f)?;
        let _meta = read_u64_le(&mut f)?;
        if &read_id(&mut f)? != b"fmt " {
            return Err(std::io::Error::other("DSF: fmt chunk missing"));
        }
        let fmt_size = read_u64_le(&mut f)?;
        let _version = read_u32_le(&mut f)?;
        let format_id = read_u32_le(&mut f)?;
        let _channel_type = read_u32_le(&mut f)?;
        let channels = read_u32_le(&mut f)? as usize;
        let dsd_rate = read_u32_le(&mut f)?;
        let bits = read_u32_le(&mut f)?;
        let samples = read_u64_le(&mut f)?;
        let block = read_u32_le(&mut f)? as usize;
        if format_id != 0 || channels == 0 || block == 0 {
            return Err(std::io::Error::other("DSF: unsupported format"));
        }
        // Skip the rest of fmt (reserved) and find "data".
        f.seek(SeekFrom::Start(28 + fmt_size))?;
        if &read_id(&mut f)? != b"data" {
            return Err(std::io::Error::other("DSF: data chunk missing"));
        }
        let _data_size = read_u64_le(&mut f)?;
        let data_start = f.stream_position()?;
        Ok(Self {
            file: f,
            channels,
            dsd_rate,
            bytes_per_channel: samples.div_ceil(8),
            data_start,
            layout: Layout::Blocks { block, lsb_first: bits == 1 },
            pos: 0,
        })
    }

    fn open_dff(mut f: BufReader<Box<dyn symphonia::core::io::MediaSource>>) -> std::io::Result<Self> {
        let _frm_size = read_u64_be(&mut f)?;
        if &read_id(&mut f)? != b"DSD " {
            return Err(std::io::Error::other("DFF: not a DSD form"));
        }
        let (mut channels, mut rate, mut compressed) = (0usize, 0u32, false);
        loop {
            let id = read_id(&mut f)?;
            let size = read_u64_be(&mut f)?;
            let start = f.stream_position()?;
            match &id {
                b"PROP" => {
                    let _snd = read_id(&mut f)?;
                    let end = start + size;
                    while f.stream_position()? + 12 <= end {
                        let sub = read_id(&mut f)?;
                        let sub_size = read_u64_be(&mut f)?;
                        let sub_start = f.stream_position()?;
                        match &sub {
                            b"FS  " => rate = read_u32_be(&mut f)?,
                            b"CHNL" => channels = read_u16_be(&mut f)? as usize,
                            b"CMPR" => compressed = &read_id(&mut f)? != b"DSD ",
                            _ => {}
                        }
                        // Chunks are padded to an even size.
                        f.seek(SeekFrom::Start(sub_start + sub_size + (sub_size & 1)))?;
                    }
                    f.seek(SeekFrom::Start(end + (size & 1)))?;
                }
                b"DSD " => {
                    if compressed {
                        return Err(std::io::Error::other("DFF: DST-compressed files are not supported"));
                    }
                    if channels == 0 || rate == 0 {
                        return Err(std::io::Error::other("DFF: properties missing"));
                    }
                    return Ok(Self {
                        file: f,
                        channels,
                        dsd_rate: rate,
                        bytes_per_channel: size / channels as u64,
                        data_start: start,
                        layout: Layout::Interleaved,
                        pos: 0,
                    });
                }
                b"DST " => return Err(std::io::Error::other("DFF: DST-compressed files are not supported")),
                _ => {
                    f.seek(SeekFrom::Start(start + size + (size & 1)))?;
                }
            }
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn duration_ms(&self) -> u64 {
        self.bytes_per_channel * 8 * 1000 / self.dsd_rate.max(1) as u64
    }

    /// Next bytes per channel (MSB first, time order), at most `CHUNK_BYTES` each. False at the end.
    pub fn read(&mut self, out: &mut [Vec<u8>]) -> std::io::Result<bool> {
        for o in out.iter_mut() {
            o.clear();
        }
        let left = self.bytes_per_channel.saturating_sub(self.pos);
        if left == 0 {
            return Ok(false);
        }
        match self.layout {
            Layout::Blocks { block, lsb_first } => {
                // Within the current block row, up to its end.
                let in_block = (self.pos % block as u64) as usize;
                let n = (block - in_block).min(CHUNK_BYTES).min(left as usize);
                let row = self.pos / block as u64;
                for (ch, o) in out.iter_mut().enumerate() {
                    let at = self.data_start + (row * self.channels as u64 + ch as u64) * block as u64 + in_block as u64;
                    self.file.seek(SeekFrom::Start(at))?;
                    o.resize(n, 0);
                    self.file.read_exact(o)?;
                    if lsb_first {
                        o.iter_mut().for_each(|b| *b = b.reverse_bits());
                    }
                }
                self.pos += n as u64;
            }
            Layout::Interleaved => {
                let n = CHUNK_BYTES.min(left as usize);
                let mut raw = vec![0u8; n * self.channels];
                self.file.read_exact(&mut raw)?;
                for (ch, o) in out.iter_mut().enumerate() {
                    o.extend(raw.iter().skip(ch).step_by(self.channels));
                }
                self.pos += n as u64;
            }
        }
        Ok(true)
    }

    /// Jumps to `ms`; returns the position reached.
    pub fn seek(&mut self, ms: u64) -> std::io::Result<u64> {
        let byte = (ms * self.dsd_rate as u64 / 8 / 1000).min(self.bytes_per_channel);
        self.pos = byte;
        if self.layout == Layout::Interleaved {
            self.file.seek(SeekFrom::Start(self.data_start + byte * self.channels as u64))?;
        }
        Ok(byte * 8 * 1000 / self.dsd_rate.max(1) as u64)
    }
}

// ---------- DSD → PCM ----------

fn windowed_sinc(taps: usize, cutoff: f64) -> Vec<f64> {
    // cutoff as a fraction of the input rate (0.5 = Nyquist); Blackman window.
    let m = (taps - 1) as f64;
    let h: Vec<f64> = (0..taps)
        .map(|i| {
            let x = i as f64 - m / 2.0;
            let sinc = if x == 0.0 { 2.0 * cutoff } else { (2.0 * std::f64::consts::PI * cutoff * x).sin() / (std::f64::consts::PI * x) };
            let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / m).cos() + 0.08 * (4.0 * std::f64::consts::PI * i as f64 / m).cos();
            sinc * w
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.into_iter().map(|v| v / sum).collect()
}

/// First stage: FIR over the bit stream, decimating by 8, with one lookup table per byte of taps.
struct ByteFir {
    /// tables[k][byte] = Σ over the 8 bits of byte k of the window: tap × (±1).
    tables: Vec<[f32; 256]>,
    /// Last `tables.len()` bytes, newest last.
    history: Vec<u8>,
}

impl ByteFir {
    fn new(taps_bytes: usize, cutoff: f64) -> Self {
        let h = windowed_sinc(taps_bytes * 8, cutoff);
        let tables = (0..taps_bytes)
            .map(|k| {
                let mut t = [0f32; 256];
                for (byte, v) in t.iter_mut().enumerate() {
                    *v = (0..8)
                        .map(|bit| {
                            // MSB is the earliest bit of the byte.
                            let on = byte & (0x80 >> bit) != 0;
                            h[k * 8 + bit] * if on { 1.0 } else { -1.0 }
                        })
                        .sum::<f64>() as f32;
                }
                t
            })
            .collect();
        // Start from digital silence (0x69 = alternating pattern ≈ 0).
        Self { tables, history: vec![0x69; taps_bytes] }
    }

    fn push(&mut self, byte: u8) -> f32 {
        self.history.rotate_left(1);
        let last = self.history.len() - 1;
        self.history[last] = byte;
        self.history.iter().zip(&self.tables).map(|(&b, t)| t[b as usize]).sum()
    }
}

/// Halving FIR stage on PCM.
struct Halver {
    taps: Vec<f32>,
    history: Vec<f32>,
    pos: usize,
    odd: bool,
}

impl Halver {
    fn new(taps: usize, cutoff: f64) -> Self {
        let h = windowed_sinc(taps, cutoff).into_iter().map(|v| v as f32).collect();
        Self { taps: h, history: vec![0.0; taps], pos: 0, odd: false }
    }

    /// Pushes one sample; returns an output sample every second call.
    fn push(&mut self, x: f32) -> Option<f32> {
        let n = self.taps.len();
        self.history[self.pos] = x;
        self.pos = (self.pos + 1) % n;
        self.odd = !self.odd;
        if self.odd {
            return None;
        }
        // Oldest sample first, without a modulo per tap (this loop dominates the conversion).
        let (newer, older) = self.history.split_at(self.pos);
        let mut acc = 0.0;
        for (t, x) in self.taps.iter().zip(older.iter().chain(newer)) {
            acc += t * x;
        }
        Some(acc)
    }
}

/// First stage: keeps everything below ~0.4 of its output Nyquist band edge.
fn first_stage() -> ByteFir {
    ByteFir::new(16, 0.45 / 8.0)
}

/// The halving stages from the first stage's output down to `target` Hz.
fn halving_stages(dsd_rate: u32, target: u32) -> Vec<Halver> {
    let stages = (dsd_rate / 8 / target).max(1).trailing_zeros() as usize;
    (0..stages)
        .map(|i| {
            let last = i + 1 == stages;
            // The last stage sets the final band: flat to ~0.43 × its output rate.
            if last { Halver::new(127, 0.225) } else { Halver::new(63, 0.21) }
        })
        .collect()
}

/// Sends a sample through all halving stages; a result comes out every 2^stages calls.
fn halve(stages: &mut [Halver], mut x: f32) -> Option<f32> {
    for h in stages {
        x = h.push(x)?;
    }
    Some((x * GAIN).clamp(-1.0, 1.0))
}

struct ChannelChain {
    first: ByteFir,
    halvers: Vec<Halver>,
}

impl ChannelChain {
    fn new(dsd_rate: u32) -> Self {
        Self { first: first_stage(), halvers: halving_stages(dsd_rate, pcm_rate(dsd_rate)) }
    }

    fn push_byte(&mut self, byte: u8, out: &mut Vec<f32>) {
        let x = self.first.push(byte);
        out.extend(halve(&mut self.halvers, x));
    }
}

/// DSD file decoded to interleaved PCM.
pub struct DsdDecoder {
    reader: DsdReader,
    chains: Vec<ChannelChain>,
    bytes: Vec<Vec<u8>>,
    per_channel: Vec<Vec<f32>>,
    pub sample_rate: u32,
    pub channels: usize,
}

impl DsdDecoder {
    pub fn open(path: &Path) -> Result<Self, String> {
        let reader = DsdReader::open(path)?;
        let channels = reader.channels;
        let chains = (0..channels).map(|_| ChannelChain::new(reader.dsd_rate)).collect();
        Ok(Self {
            sample_rate: pcm_rate(reader.dsd_rate),
            chains,
            bytes: vec![Vec::new(); channels],
            per_channel: vec![Vec::new(); channels],
            channels,
            reader,
        })
    }

    pub fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        out.clear();
        loop {
            if !self.reader.read(&mut self.bytes).map_err(|e| e.to_string())? {
                return Ok(false);
            }
            for ((bytes, chain), pcm) in self.bytes.iter().zip(&mut self.chains).zip(&mut self.per_channel) {
                pcm.clear();
                for &b in bytes {
                    chain.push_byte(b, pcm);
                }
            }
            let frames = self.per_channel.iter().map(Vec::len).min().unwrap_or(0);
            out.reserve(frames * self.channels);
            for i in 0..frames {
                for ch in &self.per_channel {
                    out.push(ch[i]);
                }
            }
            if !out.is_empty() {
                return Ok(true);
            }
        }
    }

    pub fn seek(&mut self, ms: u64) -> Result<u64, String> {
        let reached = self.reader.seek(ms).map_err(|e| e.to_string())?;
        // Fresh filters: a few ms of settling, inaudible next to a seek.
        self.chains = (0..self.channels).map(|_| ChannelChain::new(self.reader.dsd_rate)).collect();
        Ok(reached)
    }
}

// ---------- DoP (DSD over PCM) ----------

/// DoP markers, alternating frame by frame (DoP standard 1.1).
const DOP_MARKERS: [u8; 2] = [0x05, 0xFA];

/// DSD file packed into DoP frames: per channel two DSD bytes plus a marker in a 24-bit word,
/// at a sixteenth of the DSD rate. As f32 (exact for 24 bit) so it travels through the normal
/// output path; the DAC recognises the markers and plays native DSD.
pub struct DopDecoder {
    reader: DsdReader,
    bytes: Vec<Vec<u8>>,
    /// A byte left over per channel when a read ended on an odd count.
    carry: Vec<Option<u8>>,
    marker: usize,
    pub sample_rate: u32,
    pub channels: usize,
}

impl DopDecoder {
    pub fn open(path: &Path) -> Result<Self, String> {
        let reader = DsdReader::open(path)?;
        let channels = reader.channels;
        Ok(Self { sample_rate: reader.dsd_rate / 16, bytes: vec![Vec::new(); channels], carry: vec![None; channels], marker: 0, channels, reader })
    }

    /// One DoP word as f32: marker in the top byte, then the two DSD bytes (earlier one first).
    pub fn word(marker: u8, a: u8, b: u8) -> f32 {
        let v = ((marker as i32) << 24 | (a as i32) << 16 | (b as i32) << 8) >> 8;
        v as f32 / 8_388_608.0
    }

    pub fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        out.clear();
        loop {
            if !self.reader.read(&mut self.bytes).map_err(|e| e.to_string())? {
                return Ok(false);
            }
            for (bytes, carry) in self.bytes.iter_mut().zip(&mut self.carry) {
                if let Some(c) = carry.take() {
                    bytes.insert(0, c);
                }
                if bytes.len() % 2 == 1 {
                    *carry = bytes.pop();
                }
            }
            let frames = self.bytes.iter().map(|b| b.len() / 2).min().unwrap_or(0);
            out.reserve(frames * self.channels);
            for f in 0..frames {
                let marker = DOP_MARKERS[self.marker];
                self.marker ^= 1;
                for ch in &self.bytes {
                    out.push(Self::word(marker, ch[2 * f], ch[2 * f + 1]));
                }
            }
            if !out.is_empty() {
                return Ok(true);
            }
        }
    }

    pub fn seek(&mut self, ms: u64) -> Result<u64, String> {
        self.carry.iter_mut().for_each(|c| *c = None);
        self.reader.seek(ms).map_err(|e| e.to_string())
    }
}

/// Turns the DoP words the device plays back into mono PCM, only for the spectrum analyser: the
/// words themselves are markers and raw DSD bits, not sound.
pub struct DopMonitor {
    /// One first stage per channel; they are mixed to mono before the halving stages.
    firsts: Vec<ByteFir>,
    halvers: Vec<Halver>,
}

impl DopMonitor {
    /// Rate of the mono signal.
    pub const RATE: u32 = 88_200;

    /// `dop_rate`: rate of the DoP frames (a sixteenth of the DSD rate).
    pub fn new(dop_rate: u32, channels: usize) -> Self {
        Self { firsts: (0..channels).map(|_| first_stage()).collect(), halvers: halving_stages(dop_rate * 16, Self::RATE) }
    }

    /// Whole interleaved DoP frames in, mono samples appended to `out`.
    pub fn push(&mut self, frames: &[f32], out: &mut Vec<f32>) {
        let channels = self.firsts.len();
        for frame in frames.chunks_exact(channels) {
            for shift in [8, 0] {
                let mut sum = 0.0;
                for (first, &x) in self.firsts.iter_mut().zip(frame) {
                    let word = (x * 8_388_608.0) as i32;
                    // No marker: not DSD (e.g. zeros), so feed silence.
                    let dsd = DOP_MARKERS.contains(&((word >> 16) as u8));
                    sum += first.push(if dsd { (word >> shift) as u8 } else { 0x69 });
                }
                out.extend(halve(&mut self.halvers, sum / channels as f32));
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 1-bit stream of a sine (second-order sigma-delta), MSB first per byte.
    pub fn sigma_delta(freq: f64, amp: f64, rate: u32, secs: f64) -> Vec<u8> {
        let n = (rate as f64 * secs) as usize / 8 * 8;
        let (mut i1, mut i2, mut y) = (0.0f64, 0.0f64, 0.0f64);
        let mut out = vec![0u8; n / 8];
        for k in 0..n {
            let x = amp * (2.0 * std::f64::consts::PI * freq * k as f64 / rate as f64).sin();
            i1 += x - y;
            i2 += i1 - y;
            y = if i2 >= 0.0 { 1.0 } else { -1.0 };
            if y > 0.0 {
                out[k / 8] |= 0x80 >> (k % 8);
            }
        }
        out
    }

    /// Writes a stereo DSF file (block size 4096, LSB first like most files).
    pub fn write_dsf(path: &Path, left: &[u8], right: &[u8]) {
        let block = 4096usize;
        let rows = left.len().div_ceil(block);
        let mut data = Vec::new();
        for r in 0..rows {
            for ch in [left, right] {
                let mut b: Vec<u8> = ch[r * block..((r + 1) * block).min(ch.len())].iter().map(|x| x.reverse_bits()).collect();
                b.resize(block, 0);
                data.extend(b);
            }
        }
        let mut f = Vec::new();
        f.extend(b"DSD ");
        f.extend(28u64.to_le_bytes());
        f.extend((28 + 52 + 12 + data.len() as u64).to_le_bytes());
        f.extend(0u64.to_le_bytes());
        f.extend(b"fmt ");
        f.extend(52u64.to_le_bytes());
        f.extend(1u32.to_le_bytes());
        f.extend(0u32.to_le_bytes());
        f.extend(2u32.to_le_bytes());
        f.extend(2u32.to_le_bytes());
        f.extend(DSD64.to_le_bytes());
        f.extend(1u32.to_le_bytes());
        f.extend((left.len() as u64 * 8).to_le_bytes());
        f.extend((block as u32).to_le_bytes());
        f.extend(0u32.to_le_bytes());
        f.extend(b"data");
        f.extend((12 + data.len() as u64).to_le_bytes());
        f.extend(data);
        std::fs::write(path, f).unwrap();
    }

    fn write_dff(path: &Path, left: &[u8], right: &[u8]) {
        let mut prop = Vec::new();
        prop.extend(b"SND ");
        prop.extend(b"FS  ");
        prop.extend(4u64.to_be_bytes());
        prop.extend(DSD64.to_be_bytes());
        prop.extend(b"CHNL");
        prop.extend(10u64.to_be_bytes());
        prop.extend(2u16.to_be_bytes());
        prop.extend(b"SLFTSRGT");
        prop.extend(b"CMPR");
        prop.extend(20u64.to_be_bytes());
        prop.extend(b"DSD ");
        prop.extend([14]);
        prop.extend(b"not compressed");
        prop.extend([0]);
        let mut data = Vec::new();
        for (l, r) in left.iter().zip(right) {
            data.push(*l);
            data.push(*r);
        }
        let mut body = Vec::new();
        body.extend(b"DSD ");
        body.extend(b"FVER");
        body.extend(4u64.to_be_bytes());
        body.extend(0x0105_0000u32.to_be_bytes());
        body.extend(b"PROP");
        body.extend((prop.len() as u64).to_be_bytes());
        body.extend(&prop);
        body.extend(b"DSD ");
        body.extend((data.len() as u64).to_be_bytes());
        body.extend(data);
        let mut f = Vec::new();
        f.extend(b"FRM8");
        f.extend((body.len() as u64).to_be_bytes());
        f.extend(body);
        std::fs::write(path, f).unwrap();
    }

    /// RMS level of a PCM channel (after the filters settled) and its zero-crossing frequency.
    fn analyse(pcm: &[f32], rate: u32) -> (f64, f64) {
        let x = &pcm[pcm.len() / 4..];
        let rms = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
        let crossings = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        (rms, crossings as f64 * rate as f64 / x.len() as f64)
    }

    fn decode(path: &Path) -> (DsdDecoder, Vec<f32>, Vec<f32>) {
        let mut dec = DsdDecoder::open(path).unwrap();
        let (mut l, mut r, mut buf) = (Vec::new(), Vec::new(), Vec::new());
        while dec.next_chunk(&mut buf).unwrap() {
            for [a, b] in buf.as_chunks::<2>().0 {
                l.push(*a);
                r.push(*b);
            }
        }
        (dec, l, r)
    }

    #[test]
    fn dsf_and_dff_decode_to_the_same_sine() {
        let dir = tempfile::tempdir().unwrap();
        let left = sigma_delta(1_000.0, 0.5, DSD64, 1.0);
        let right = sigma_delta(3_000.0, 0.25, DSD64, 1.0);
        for name in ["t.dsf", "t.dff"] {
            let path = dir.path().join(name);
            if name.ends_with("dsf") { write_dsf(&path, &left, &right) } else { write_dff(&path, &left, &right) }
            let (dec, l, r) = decode(&path);
            assert_eq!((dec.sample_rate, dec.channels), (88_200, 2), "{name}");
            // One second at 88.2 kHz (filter delay aside).
            assert!((l.len() as i64 - 88_200).abs() < 200, "{name}: {}", l.len());
            let (rms_l, f_l) = analyse(&l, 88_200);
            let (rms_r, f_r) = analyse(&r, 88_200);
            // 50 % modulation → full scale after +6 dB: sine RMS 0.707 × 0.5 × 2.
            assert!((rms_l - 0.707).abs() < 0.05, "{name}: rms {rms_l}");
            assert!((rms_r - 0.354).abs() < 0.03, "{name}: rms {rms_r}");
            assert!((f_l - 1_000.0).abs() < 15.0, "{name}: {f_l} Hz");
            assert!((f_r - 3_000.0).abs() < 30.0, "{name}: {f_r} Hz");
        }
    }

    #[test]
    fn seek_and_duration() {
        let dir = tempfile::tempdir().unwrap();
        let tone = sigma_delta(500.0, 0.3, DSD64, 2.0);
        let path = dir.path().join("t.dsf");
        write_dsf(&path, &tone, &tone);
        let mut dec = DsdDecoder::open(&path).unwrap();
        assert_eq!(dec.reader.duration_ms(), 2_000);
        assert_eq!(dec.seek(1_500).unwrap(), 1_500);
        let mut buf = Vec::new();
        let mut frames = 0;
        while dec.next_chunk(&mut buf).unwrap() {
            frames += buf.len() / 2;
        }
        assert!((frames as i64 - 44_100).abs() < 200, "{frames}");
    }

    /// A DSD64 test file to listen to: `set DSD_OUT=C:\\path\\test.dsf` then
    /// `cargo test --release write_listening_file -- --ignored`
    #[test]
    #[ignore]
    fn write_listening_file() {
        let out = std::env::var("DSD_OUT").expect("set DSD_OUT");
        // A-minor chord, 20 s, −6 dB below SACD reference.
        let secs = 20.0;
        let n = (DSD64 as f64 * secs) as usize / 8 * 8;
        let (mut i1, mut i2, mut y) = (0.0f64, 0.0f64, 0.0f64);
        let mut bytes = vec![0u8; n / 8];
        for k in 0..n {
            let t = k as f64 / DSD64 as f64;
            let x = 0.16 * [220.0, 261.63, 329.63].iter().map(|f| (2.0 * std::f64::consts::PI * f * t).sin()).sum::<f64>();
            i1 += x - y;
            i2 += i1 - y;
            y = if i2 >= 0.0 { 1.0 } else { -1.0 };
            if y > 0.0 {
                bytes[k / 8] |= 0x80 >> (k % 8);
            }
        }
        write_dsf(Path::new(&out), &bytes, &bytes);
    }

    #[test]
    fn dop_frames_carry_markers_and_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let left: Vec<u8> = (0..8192u32).map(|i| (i % 251) as u8).collect();
        let right: Vec<u8> = left.iter().map(|b| !b).collect();
        let path = dir.path().join("t.dsf");
        write_dsf(&path, &left, &right);
        let mut dec = DopDecoder::open(&path).unwrap();
        assert_eq!((dec.sample_rate, dec.channels), (DSD64 / 16, 2));
        let mut all = Vec::new();
        let mut buf = Vec::new();
        while dec.next_chunk(&mut buf).unwrap() {
            all.extend_from_slice(&buf);
        }
        assert_eq!(all.len(), 8192);
        // Back to 24-bit words: marker, then two bytes in time order, per channel.
        let word = |x: f32| ((x * 8_388_608.0).round() as i32) & 0xFF_FFFF;
        for f in 0..4096 {
            let (l, r) = (word(all[2 * f]), word(all[2 * f + 1]));
            let marker = if f % 2 == 0 { 0x05 } else { 0xFA };
            assert_eq!(l >> 16, marker);
            assert_eq!(r >> 16, marker);
            assert_eq!(((l >> 8) & 0xFF, l & 0xFF), (left[2 * f] as i32, left[2 * f + 1] as i32));
            assert_eq!(((r >> 8) & 0xFF, r & 0xFF), (right[2 * f] as i32, right[2 * f + 1] as i32));
        }
    }

    /// What the spectrum analyser sees during native DSD must be the music, at every DSD rate.
    #[test]
    fn dop_monitor_recovers_the_sound() {
        for factor in [1, 2, 4] {
            let rate = DSD64 * factor;
            let tone = sigma_delta(1_000.0, 0.5, rate, 0.5);
            let frames: Vec<f32> = tone
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .flat_map(|(i, &[a, b])| [DopDecoder::word(DOP_MARKERS[i % 2], a, b); 2])
                .collect();
            let mut pcm = Vec::new();
            DopMonitor::new(rate / 16, 2).push(&frames, &mut pcm);
            assert!((pcm.len() as i64 - 44_100).abs() < 200, "x{factor}: {}", pcm.len());
            let (rms, freq) = analyse(&pcm, DopMonitor::RATE);
            assert!((rms - 0.707).abs() < 0.05, "x{factor}: rms {rms}");
            assert!((freq - 1_000.0).abs() < 15.0, "x{factor}: {freq} Hz");
        }
        // Plain zeros carry no marker: silence, not full-scale DC.
        let mut pcm = Vec::new();
        DopMonitor::new(DSD64 / 16, 2).push(&vec![0.0; 20_000], &mut pcm);
        assert!(pcm.iter().all(|x| x.abs() < 0.01));
    }

    #[test]
    fn rates() {
        assert_eq!(pcm_rate(DSD64), 88_200);
        assert_eq!(pcm_rate(DSD64 * 2), 176_400);
        assert_eq!(pcm_rate(DSD64 * 4), 176_400);
        assert_eq!(ChannelChain::new(DSD64).halvers.len(), 2);
        assert_eq!(ChannelChain::new(DSD64 * 2).halvers.len(), 2);
        assert_eq!(ChannelChain::new(DSD64 * 4).halvers.len(), 3);
    }
}
