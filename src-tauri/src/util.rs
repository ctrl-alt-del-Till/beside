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

#[cfg(test)]
mod tests {
    #[test]
    fn url_encode_keeps_unreserved_only() {
        assert_eq!(super::url_encode("Björk & Co/ä~x"), "Bj%C3%B6rk%20%26%20Co%2F%C3%A4~x");
    }
}
