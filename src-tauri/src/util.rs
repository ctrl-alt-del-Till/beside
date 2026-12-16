//! Small helpers shared across modules.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Current Unix time in seconds.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Percent-encodes everything but unreserved characters (RFC 3986), for query values and paths.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn base() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    // HTTP errors are read as answers (status + body), never as transport errors.
    ureq::Agent::config_builder().http_status_as_error(false).user_agent(crate::USER_AGENT)
}

/// HTTP client for API calls: the whole request may take at most `timeout_secs`.
pub fn http_agent(timeout_secs: u64) -> ureq::Agent {
    base().timeout_global(Some(Duration::from_secs(timeout_secs))).build().into()
}

/// HTTP client for long downloads and streams: limits for connecting and the first answer, and
/// optionally for each read, but none for the whole transfer.
pub fn stream_agent(connect: Duration, response: Duration, per_read: Option<Duration>) -> ureq::Agent {
    base().timeout_connect(Some(connect)).timeout_recv_response(Some(response)).timeout_per_read(per_read).build().into()
}

/// Test helper: writes a 16-bit PCM WAV file with interleaved `samples`.
#[cfg(test)]
pub fn write_test_wav(path: &std::path::Path, rate: u32, channels: u16, samples: impl IntoIterator<Item = i16>) {
    let data: Vec<u8> = samples.into_iter().flat_map(i16::to_le_bytes).collect();
    let block = channels * 2;
    let mut b = Vec::with_capacity(44 + data.len());
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * block as u32).to_le_bytes());
    b.extend_from_slice(&block.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&data);
    std::fs::write(path, b).unwrap();
}

#[cfg(test)]
mod tests {
    #[test]
    fn url_encode_keeps_unreserved_only() {
        assert_eq!(super::url_encode("Björk & Co/ä~x"), "Bj%C3%B6rk%20%26%20Co%2F%C3%A4~x");
    }
}
