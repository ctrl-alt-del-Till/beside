//! Windows: WASAPI in exclusive mode. BeSide owns the device, Windows' mixer is out of the way and
//! the device runs at the track's own rate and bit depth, so PCM can reach the DAC bit for bit and
//! DoP (DSD over PCM) works.
//!
//! A thread of its own renders event-driven: it pulls frames through the same callback as the
//! shared-mode output (`output::fill`) and converts them to the device's integer format.

use super::output::{Callback, fill};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use wasapi::{Direction, SampleType, StreamMode, WaveFormat};

/// The format the device accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceFormat {
    /// Bits per sample in the buffer (16, 24 or 32).
    pub store_bits: u16,
    /// Bits that carry audio (16, 24 or 32).
    pub valid_bits: u16,
    pub float: bool,
}

impl DeviceFormat {
    pub fn label(&self) -> String {
        if self.float {
            "F32".into()
        } else if self.store_bits == self.valid_bits {
            format!("I{}", self.valid_bits)
        } else {
            format!("I{} in {}", self.valid_bits, self.store_bits)
        }
    }
}

pub struct ExclusiveStream {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ExclusiveStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Formats to try, best first. DoP needs at least 24 valid bits.
fn candidates(dop: bool) -> Vec<(u16, u16, SampleType)> {
    let mut list = vec![(32, 24, SampleType::Int), (24, 24, SampleType::Int), (32, 32, SampleType::Int)];
    if !dop {
        list.push((16, 16, SampleType::Int));
        list.push((32, 32, SampleType::Float));
    }
    list
}

/// cpal's device id is "<host>:<endpoint id>"; WASAPI wants the endpoint id.
fn endpoint_id(cpal_id: &str) -> &str {
    cpal_id.split_once(':').map_or(cpal_id, |(_, id)| id)
}

struct Opened {
    device: String,
    format: DeviceFormat,
}

/// Opens the device exclusively at `rate` with `channels` and starts rendering from `cb`.
pub fn open(
    device_id: Option<&str>,
    rate: u32,
    channels: usize,
    dop: bool,
    mut cb: Callback,
) -> Result<(ExclusiveStream, String, DeviceFormat), String> {
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<Result<Opened, String>>();
    let device_id = device_id.map(|id| endpoint_id(id).to_string());
    let stop_thread = stop.clone();
    let thread = std::thread::Builder::new()
        .name("wasapi-exclusive".into())
        .spawn(move || {
            let _ = wasapi::initialize_mta();
            let setup = (|| -> Result<_, String> {
                let enumerator = wasapi::DeviceEnumerator::new().map_err(|e| e.to_string())?;
                let device = match &device_id {
                    Some(id) => enumerator.get_device(id).or_else(|_| enumerator.get_default_device(Direction::Render)),
                    None => enumerator.get_default_device(Direction::Render),
                }
                .map_err(|e| e.to_string())?;
                let name = device.get_friendlyname().unwrap_or_default();
                let mut client = device.get_iaudioclient().map_err(|e| e.to_string())?;
                let (wave, format) = candidates(dop)
                    .into_iter()
                    .find_map(|(store, valid, kind)| {
                        let want = WaveFormat::new(store as usize, valid as usize, kind, rate as usize, channels, None);
                        client
                            .is_supported_exclusive_with_quirks(&want)
                            .ok()
                            .map(|w| (w, DeviceFormat { store_bits: store, valid_bits: valid, float: kind == SampleType::Float }))
                    })
                    .ok_or_else(|| crate::errors::err("playback.exclusive_format", rate))?;
                let (_default, min_period) = client.get_device_period().map_err(|e| e.to_string())?;
                // About 10 ms periods: low latency without stressing slower drivers.
                let period = client.calculate_aligned_period_near(min_period.max(100_000), Some(128), &wave).unwrap_or(min_period);
                let mode = StreamMode::EventsExclusive { period_hns: period };
                if let Err(e) = client.initialize_client(&wave, Direction::Render, mode, None) {
                    // Unaligned buffer: retry with the size the driver suggests (as the docs describe).
                    let size = client.get_buffer_size().map_err(|_| busy_or(&e))?;
                    let aligned = wasapi::calculate_period_100ns(size as i64, rate as i64);
                    client = device.get_iaudioclient().map_err(|e| e.to_string())?;
                    client
                        .initialize_client(&wave, Direction::Render, StreamMode::EventsExclusive { period_hns: aligned }, None)
                        .map_err(|e| busy_or(&e))?;
                }
                let event = client.set_get_eventhandle().map_err(|e| e.to_string())?;
                let render = client.get_audiorenderclient().map_err(|e| e.to_string())?;
                Ok((client, event, render, name, format))
            })();
            let (client, event, render, name, format) = match setup {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };
            let block = channels * format.store_bits as usize / 8;
            let mut floats: Vec<f32> = Vec::new();
            let mut bytes: Vec<u8> = Vec::new();
            let mut write = |frames: usize, cb: &mut Callback| -> Result<(), String> {
                floats.resize(frames * channels, 0.0);
                fill(&mut floats, channels, cb);
                bytes.clear();
                bytes.reserve(frames * block);
                convert(&floats, format, &mut bytes);
                render.write_to_device(&bytes, None).map_err(|e| e.to_string())
            };
            // Fill the whole buffer before starting, so playback starts with audio.
            let ready = client
                .get_available_space_in_frames()
                .map_err(|e| e.to_string())
                .and_then(|n| write(n as usize, &mut cb))
                .and_then(|_| client.start_stream().map_err(|e| e.to_string()));
            if let Err(e) = ready {
                let _ = tx.send(Err(e));
                return;
            }
            let _ = tx.send(Ok(Opened { device: name, format }));
            while !stop_thread.load(Ordering::SeqCst) {
                if event.wait_for_event(200).is_err() {
                    continue;
                }
                let n = match client.get_available_space_in_frames() {
                    Ok(n) => n as usize,
                    Err(_) => {
                        cb.shared.failed.store(true, Ordering::SeqCst);
                        break;
                    }
                };
                if n > 0 && write(n, &mut cb).is_err() {
                    // Device gone: the engine reopens (or falls back) like with an unplugged device.
                    cb.shared.failed.store(true, Ordering::SeqCst);
                    break;
                }
            }
            let _ = client.stop_stream();
        })
        .map_err(|e| e.to_string())?;
    match rx.recv() {
        Ok(Ok(opened)) => Ok((ExclusiveStream { stop, thread: Some(thread) }, opened.device, opened.format)),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => Err("exclusive output thread ended".into()),
    }
}

/// HRESULT AUDCLNT_E_DEVICE_IN_USE / EXCLUSIVE_MODE_NOT_ALLOWED as user-facing codes.
fn busy_or(e: &wasapi::WasapiError) -> String {
    if let wasapi::WasapiError::Windows(w) = e {
        match w.code().0 as u32 {
            0x8889_000A => return crate::errors::err0("playback.exclusive_busy"),
            0x8889_000E => return crate::errors::err0("playback.exclusive_not_allowed"),
            _ => {}
        }
    }
    e.to_string()
}

/// f32 samples to the device's format, exactly for 16/24-bit sources (no dither: an f32 holds
/// 24-bit values exactly, so bit-perfect input stays bit-perfect).
pub fn convert(samples: &[f32], f: DeviceFormat, out: &mut Vec<u8>) {
    if f.float {
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        return;
    }
    match (f.store_bits, f.valid_bits) {
        (16, _) => {
            for &s in samples {
                let v = (s * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        (24, _) => {
            for &s in samples {
                let v = (s * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                out.extend_from_slice(&v.to_le_bytes()[..3]);
            }
        }
        _ => {
            // 24 bit in a 32-bit container (also used for 32-bit devices: f32 carries 24 bits).
            for &s in samples {
                let v = (s * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                out.extend_from_slice(&(v << 8).to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_conversion_is_exact() {
        let samples = [0.0, 1.0 / 8_388_608.0, -1.0, 0.5, 8_388_607.0 / 8_388_608.0];
        let mut out = Vec::new();
        convert(&samples, DeviceFormat { store_bits: 24, valid_bits: 24, float: false }, &mut out);
        let back: Vec<i32> = out.as_chunks::<3>().0.iter().map(|b| i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8).collect();
        assert_eq!(back, vec![0, 1, -8_388_608, 4_194_304, 8_388_607]);
        out.clear();
        convert(&[1.0 / 32_768.0, -0.5], DeviceFormat { store_bits: 32, valid_bits: 24, float: false }, &mut out);
        let back: Vec<i32> = out.as_chunks::<4>().0.iter().map(|b| i32::from_le_bytes(*b) >> 8).collect();
        assert_eq!(back, vec![256, -4_194_304]);
        assert_eq!(endpoint_id("wasapi:{0.0.0.00000000}.{abc}"), "{0.0.0.00000000}.{abc}");
    }
}
