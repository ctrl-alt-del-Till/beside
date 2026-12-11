//! Exclusive output on macOS: the device is hogged (no other app, no system mixer) and its
//! physical format is set to the track's rate at integer bit depth. The stream itself is a cpal
//! stream in I32, which CoreAudio passes to a 24/32-bit integer device without changing a bit.

use coreaudio::audio_unit::audio_format::LinearPcmFlags;
use coreaudio::audio_unit::macos_helpers::{
    find_matching_physical_format, get_default_device_id, get_device_id_from_name, get_hogging_pid,
    set_device_physical_stream_format, toggle_hog_mode,
};
use coreaudio::audio_unit::{SampleFormat, StreamFormat};

/// Exclusive access to a device; given back when dropped.
pub struct HogGuard {
    device: u32,
}

impl Drop for HogGuard {
    fn drop(&mut self) {
        if get_hogging_pid(self.device).ok() == Some(std::process::id() as i32) {
            let _ = toggle_hog_mode(self.device);
        }
    }
}

/// Physical formats to try, best first. DoP needs at least 24 integer bits.
fn candidates(dop: bool) -> &'static [(SampleFormat, &'static str)] {
    if dop {
        &[(SampleFormat::I24, "I24"), (SampleFormat::I32, "I32")]
    } else {
        &[(SampleFormat::I24, "I24"), (SampleFormat::I32, "I32"), (SampleFormat::F32, "F32"), (SampleFormat::I16, "I16")]
    }
}

/// Takes over the device named `name` (or the default output) and sets its physical format to
/// `rate`/`channels`. Returns the guard and the format it got ("I24", …).
pub fn prepare(name: &str, rate: u32, channels: usize, dop: bool) -> Result<(HogGuard, &'static str), String> {
    let device = get_device_id_from_name(name, false)
        .or_else(|| get_default_device_id(false))
        .ok_or_else(|| crate::errors::err0("playback.no_device"))?;

    let me = std::process::id() as i32;
    match get_hogging_pid(device) {
        Ok(-1) => {
            if toggle_hog_mode(device).map_err(|e| format!("{e:?}"))? != me {
                return Err(crate::errors::err0("playback.exclusive_busy"));
            }
        }
        Ok(pid) if pid == me => {}
        Ok(_) => return Err(crate::errors::err0("playback.exclusive_busy")),
        Err(e) => return Err(format!("{e:?}")),
    }
    let guard = HogGuard { device };

    for &(sample_format, label) in candidates(dop) {
        let wanted = StreamFormat { sample_rate: rate as f64, sample_format, flags: LinearPcmFlags::empty(), channels: channels as u32 };
        let Some(mut asbd) = find_matching_physical_format(device, wanted) else { continue };
        // A matching range may report another current rate: ask for the track's.
        asbd.mSampleRate = rate as f64;
        if set_device_physical_stream_format(device, asbd).is_ok() {
            return Ok((guard, label));
        }
    }
    Err(crate::errors::err("playback.exclusive_format", rate))
}
