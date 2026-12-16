//! A streamed file as a seekable source for the decoders. A download thread writes the file into
//! a temporary file; reads wait until their bytes are there. A seek far beyond the downloaded part
//! starts a new download there (HTTP Range), so seeking does not wait for the whole file.
//! Connecting and waiting are interruptible (`playback::interrupt_streams`): a slow or unreachable
//! server never keeps the player from starting something else.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::playback::{WAIT_SLICE, stream_generation};

/// A read this far ahead of the download waits for it instead of starting a new one.
const WAIT_AHEAD: u64 = 4 * 1024 * 1024;
/// A download that brings nothing new for this long counts as broken.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const CHUNK: usize = 64 * 1024;

#[derive(Default)]
struct State {
    /// Downloaded byte ranges [start, end), sorted and merged.
    ranges: Vec<(u64, u64)>,
    /// Where the running download started and how far it got.
    dl_start: u64,
    dl_pos: u64,
    dl_running: bool,
    error: Option<String>,
}

impl State {
    fn add(&mut self, start: u64, end: u64) {
        self.ranges.push((start, end));
        self.ranges.sort_unstable();
        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(self.ranges.len());
        for &(s, e) in &self.ranges {
            match merged.last_mut() {
                Some(last) if s <= last.1 => last.1 = last.1.max(e),
                _ => merged.push((s, e)),
            }
        }
        self.ranges = merged;
    }

    /// End of the downloaded range containing `pos`.
    fn available(&self, pos: u64) -> Option<u64> {
        self.ranges.iter().find(|&&(s, e)| s <= pos && pos < e).map(|&(_, e)| e)
    }
}

struct Inner {
    url: String,
    len: u64,
    file: Mutex<File>,
    state: Mutex<State>,
    changed: Condvar,
    /// Bumped for every new download; older download threads stop.
    generation: AtomicU64,
    closed: AtomicBool,
    ranges_supported: bool,
}

pub struct HttpSource {
    inner: Arc<Inner>,
    pos: u64,
    /// `stream_generation` when opened: a newer one means the player moved on.
    generation: u64,
    _temp: tempfile::TempPath,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent(crate::USER_AGENT)
        .build()
        .into()
}

fn request(url: &str, from: u64) -> Result<ureq::http::Response<ureq::Body>, String> {
    let r = agent()
        .get(url)
        .header("Range", format!("bytes={from}-"))
        .call()
        .map_err(|e| crate::errors::err("navidrome.unreachable", e))?;
    match r.status().as_u16() {
        200 | 206 => Ok(r),
        401 | 403 => Err(crate::errors::err0("navidrome.auth")),
        404 => Err(crate::errors::err0("navidrome.not_found")),
        s => Err(crate::errors::err("navidrome.failed", format!("HTTP {s}"))),
    }
}

/// Total size from `Content-Range: bytes 0-99/100` or `Content-Length`.
fn total_len(r: &ureq::http::Response<ureq::Body>) -> Option<u64> {
    let header = |name: &str| r.headers().get(name).and_then(|v| v.to_str().ok());
    if let Some(total) = header("content-range").and_then(|v| v.rsplit('/').next()).and_then(|t| t.trim().parse().ok()) {
        return Some(total);
    }
    header("content-length").and_then(|v| v.trim().parse().ok())
}

impl HttpSource {
    pub fn open(url: &str) -> Result<Self, String> {
        let generation = stream_generation();
        // Connect in a thread, so the wait can be cut short.
        let (tx, rx) = std::sync::mpsc::channel();
        let u = url.to_string();
        std::thread::Builder::new()
            .name("navidrome-connect".into())
            .spawn(move || {
                let _ = tx.send(request(&u, 0));
            })
            .map_err(|e| e.to_string())?;
        let response = loop {
            match rx.recv_timeout(WAIT_SLICE) {
                Ok(r) => break r?,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if stream_generation() == generation => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Err(crate::errors::err0("navidrome.interrupted")),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(crate::errors::err("navidrome.failed", "connect")),
            }
        };
        let len = total_len(&response).ok_or_else(|| crate::errors::err("navidrome.failed", "no length"))?;
        let ranges_supported = response.status().as_u16() == 206
            || response.headers().get("accept-ranges").and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("bytes"));
        let temp = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
        let (file, path) = temp.into_parts();
        let inner = Arc::new(Inner {
            url: url.to_string(),
            len,
            file: Mutex::new(file),
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            generation: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            ranges_supported,
        });
        start_download(&inner, 0, Some(response));
        Ok(Self { inner, pos: 0, generation, _temp: path })
    }
}

impl Drop for HttpSource {
    fn drop(&mut self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        self.inner.changed.notify_all();
    }
}

/// Starts a download from `from` (with the response already open, for the first one).
fn start_download(inner: &Arc<Inner>, from: u64, response: Option<ureq::http::Response<ureq::Body>>) {
    let generation = inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(mut st) = inner.state.lock() {
        st.dl_start = from;
        st.dl_pos = from;
        st.dl_running = true;
        st.error = None;
    }
    let inner = inner.clone();
    let _ = std::thread::Builder::new().name("navidrome-stream".into()).spawn(move || {
        let current = || inner.generation.load(Ordering::SeqCst) == generation && !inner.closed.load(Ordering::SeqCst);
        let result = (|| -> Result<(), String> {
            let response = match response {
                Some(r) => r,
                None => {
                    let r = request(&inner.url, from)?;
                    if from > 0 && r.status().as_u16() != 206 {
                        return Err(crate::errors::err("navidrome.failed", "no range support"));
                    }
                    r
                }
            };
            let mut body = response.into_body().into_reader();
            let mut buf = vec![0u8; CHUNK];
            let mut pos = from;
            while current() && pos < inner.len {
                let n = body.read(&mut buf).map_err(|e| crate::errors::err("navidrome.unreachable", e))?;
                if n == 0 {
                    break;
                }
                {
                    let mut f = inner.file.lock().map_err(|e| e.to_string())?;
                    f.seek(SeekFrom::Start(pos)).and_then(|_| f.write_all(&buf[..n])).map_err(|e| e.to_string())?;
                }
                let mut st = inner.state.lock().map_err(|e| e.to_string())?;
                st.add(pos, pos + n as u64);
                pos += n as u64;
                if inner.generation.load(Ordering::SeqCst) == generation {
                    st.dl_pos = pos;
                }
                drop(st);
                inner.changed.notify_all();
            }
            Ok(())
        })();
        if let Ok(mut st) = inner.state.lock()
            && inner.generation.load(Ordering::SeqCst) == generation
        {
            st.dl_running = false;
            if let Err(e) = result {
                st.error = Some(e);
            }
        }
        inner.changed.notify_all();
    });
}

impl Read for HttpSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let inner = self.inner.clone();
        if self.pos >= inner.len || buf.is_empty() {
            return Ok(0);
        }
        let mut st = inner.state.lock().map_err(|e| std::io::Error::other(e.to_string()))?;
        let mut progress = (st.ranges.clone(), Instant::now());
        loop {
            if let Some(end) = st.available(self.pos) {
                drop(st);
                let n = buf.len().min((end - self.pos) as usize);
                let mut f = inner.file.lock().map_err(|e| std::io::Error::other(e.to_string()))?;
                f.seek(SeekFrom::Start(self.pos))?;
                let n = f.read(&mut buf[..n])?;
                self.pos += n as u64;
                return Ok(n);
            }
            if let Some(err) = &st.error {
                return Err(std::io::Error::other(err.clone()));
            }
            let coming = st.dl_running && st.dl_start <= self.pos && self.pos <= st.dl_pos + WAIT_AHEAD;
            if !coming && (inner.ranges_supported || !st.dl_running) {
                drop(st);
                start_download(&inner, self.pos, None);
                st = inner.state.lock().map_err(|e| std::io::Error::other(e.to_string()))?;
                continue;
            }
            st = inner.changed.wait_timeout(st, WAIT_SLICE).map_err(|e| std::io::Error::other(e.to_string()))?.0;
            if inner.closed.load(Ordering::SeqCst) || stream_generation() != self.generation {
                return Err(std::io::Error::other("closed"));
            }
            if st.ranges != progress.0 {
                progress = (st.ranges.clone(), Instant::now());
            } else if progress.1.elapsed() >= STALL_TIMEOUT {
                return Err(std::io::Error::other(crate::errors::err("navidrome.unreachable", "timeout")));
            }
        }
    }
}

impl Seek for HttpSource {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let len = self.inner.len as i64;
        let target = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(d) => len + d,
            SeekFrom::Current(d) => self.pos as i64 + d,
        };
        if target < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

impl symphonia::core::io::MediaSource for HttpSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.inner.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_merge() {
        let mut st = State::default();
        st.add(10, 20);
        st.add(0, 5);
        st.add(5, 10);
        st.add(30, 40);
        assert_eq!(st.ranges, vec![(0, 20), (30, 40)]);
        assert_eq!(st.available(19), Some(20));
        assert_eq!(st.available(20), None);
        assert_eq!(st.available(35), Some(40));
    }

    /// A tiny HTTP server with Range support: the source must read the same bytes back,
    /// also after seeking far ahead (second download).
    #[test]
    fn reads_and_seeks_over_http() {
        use std::net::TcpListener;
        let data: Arc<Vec<u8>> = Arc::new((0..20_000_000u32).map(|i| (i % 251) as u8).collect());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let served = data.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let served = served.clone();
                std::thread::spawn(move || {
                    let mut req = [0u8; 2048];
                    let n = stream.read(&mut req).unwrap_or(0);
                    let req = String::from_utf8_lossy(&req[..n]).to_lowercase();
                    let from: usize = req
                        .lines()
                        .find_map(|l| l.strip_prefix("range: bytes="))
                        .and_then(|r| r.trim_end_matches('-').trim().trim_end_matches('-').parse().ok())
                        .unwrap_or(0);
                    let body = &served[from..];
                    let head = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        body.len(),
                        from,
                        served.len() - 1,
                        served.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body);
                });
            }
        });
        let mut src = HttpSource::open(&format!("http://{addr}/file")).unwrap();
        let mut buf = vec![0u8; 1000];
        src.read_exact(&mut buf).unwrap();
        assert_eq!(&buf[..], &data[..1000]);
        src.seek(SeekFrom::Start(18_000_000)).unwrap();
        src.read_exact(&mut buf).unwrap();
        assert_eq!(&buf[..], &data[18_000_000..18_001_000]);
        src.seek(SeekFrom::End(-10)).unwrap();
        let mut tail = Vec::new();
        src.read_to_end(&mut tail).unwrap();
        assert_eq!(&tail[..], &data[data.len() - 10..]);
        src.seek(SeekFrom::Start(500)).unwrap();
        src.read_exact(&mut buf).unwrap();
        assert_eq!(&buf[..], &data[500..1500]);
    }
}
