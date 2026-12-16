//! A live radio stream as a (non-seekable) media source. A background thread reads the HTTP
//! stream into a buffer, strips ICY metadata (reporting the "StreamTitle"), resolves .pls/.m3u
//! playlists and reconnects a few times if the connection drops. Connecting happens in that
//! thread too: the playback thread only waits in short slices and gives up at once when another
//! track is started (`interrupt`), so a slow station never blocks the player for long.

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::errors::{err, err0};

/// Buffered before decoding starts (about 2–4 s of a typical stream).
const PREBUFFER: usize = 48 * 1024;
const MAX_BUFFER: usize = 2 * 1024 * 1024;
/// Without new data for this long the stream counts as ended.
const STALL: Duration = Duration::from_secs(15);
const RECONNECTS: u32 = 3;
/// A connection that delivered at least this much counts as working (resets the retry count).
const HEALTHY: usize = 64 * 1024;
/// Waits are cut into slices this long, to notice `interrupt` quickly.
const SLICE: Duration = Duration::from_millis(100);

/// Bumped whenever the player starts something else: waiting streams give up.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Makes every stream that is still connecting or waiting for data give up (see `Player::send`).
pub fn interrupt() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

pub type TitleSink = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Default)]
struct Buf {
    data: VecDeque<u8>,
    /// The thread gave up (error or too many reconnects).
    ended: bool,
    error: Option<String>,
}

struct Shared {
    buf: Mutex<Buf>,
    cv: Condvar,
    stop: AtomicBool,
}

pub struct RadioSource {
    shared: Arc<Shared>,
    generation: u64,
}

/// "StreamTitle='Artist - Title';StreamUrl='';" → "Artist - Title" (None if empty).
pub fn parse_stream_title(meta: &[u8]) -> Option<String> {
    let text = match std::str::from_utf8(meta) {
        Ok(s) => s.to_string(),
        // Many stations send Latin-1.
        Err(_) => meta.iter().map(|&b| b as char).collect(),
    };
    let text = text.trim_end_matches('\0');
    let start = text.find("StreamTitle='")? + "StreamTitle='".len();
    let rest = &text[start..];
    let end = rest.find("';").unwrap_or(rest.len());
    let title = rest[..end].trim();
    (!title.is_empty()).then(|| title.to_string())
}

/// First stream address in a .pls or .m3u playlist.
pub fn playlist_entry(body: &str) -> Option<String> {
    body.lines()
        .map(str::trim)
        .map(|l| match l.split_once('=') {
            Some((k, v)) if k.to_ascii_lowercase().starts_with("file") => v.trim(),
            _ => l,
        })
        .find(|l| l.starts_with("http://") || l.starts_with("https://"))
        .map(str::to_string)
}

/// Splits stream bytes into audio and ICY metadata blocks (every `metaint` audio bytes a length
/// byte, then length × 16 bytes of metadata).
pub struct IcyParser {
    metaint: usize,
    until_meta: usize,
    meta_left: Option<usize>,
    meta: Vec<u8>,
}

impl IcyParser {
    pub fn new(metaint: usize) -> Self {
        Self { metaint, until_meta: metaint, meta_left: None, meta: Vec::new() }
    }

    /// Feeds bytes; audio goes to `audio`, finished metadata blocks to `on_meta`.
    pub fn feed(&mut self, mut input: &[u8], audio: &mut Vec<u8>, mut on_meta: impl FnMut(&[u8])) {
        if self.metaint == 0 {
            audio.extend_from_slice(input);
            return;
        }
        while !input.is_empty() {
            match self.meta_left {
                None if self.until_meta > 0 => {
                    let n = self.until_meta.min(input.len());
                    audio.extend_from_slice(&input[..n]);
                    self.until_meta -= n;
                    input = &input[n..];
                }
                None => {
                    let len = input[0] as usize * 16;
                    input = &input[1..];
                    if len == 0 {
                        self.until_meta = self.metaint;
                    } else {
                        self.meta.clear();
                        self.meta_left = Some(len);
                    }
                }
                Some(left) => {
                    let n = left.min(input.len());
                    self.meta.extend_from_slice(&input[..n]);
                    input = &input[n..];
                    if left == n {
                        on_meta(&self.meta);
                        self.meta_left = None;
                        self.until_meta = self.metaint;
                    } else {
                        self.meta_left = Some(left - n);
                    }
                }
            }
        }
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(10)))
        .timeout_per_read(Some(STALL))
        .http_status_as_error(false)
        .user_agent(crate::USER_AGENT)
        .build()
        .into()
}

/// Opens the stream (following one playlist level). Returns the body reader and the ICY interval.
fn connect(url: &str) -> Result<(Box<dyn Read + Send>, usize), String> {
    let mut url = url.to_string();
    for _ in 0..2 {
        let resp = agent().get(&url).header("Icy-MetaData", "1").call().map_err(|e| err("radio.unreachable", e))?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(err("radio.http_status", status));
        }
        let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
        let lower = url.to_ascii_lowercase();
        let path = lower.split('?').next().unwrap_or("");
        let is_list = ctype.contains("scpls") || ctype.contains("mpegurl") || ctype.contains("x-pls")
            || path.ends_with(".pls") || path.ends_with(".m3u") || path.ends_with(".m3u8");
        if is_list {
            let mut body = String::new();
            resp.into_body().into_reader().take(64 * 1024).read_to_string(&mut body).map_err(|e| err("radio.unreachable", e))?;
            if body.contains("#EXT-X-") {
                return Err(err0("radio.hls"));
            }
            url = playlist_entry(&body).ok_or_else(|| err0("radio.bad_playlist"))?;
            continue;
        }
        if ctype.contains("text/html") {
            return Err(err0("radio.not_audio"));
        }
        let metaint = resp.headers().get("icy-metaint").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        return Ok((Box::new(resp.into_body().into_reader()), metaint));
    }
    Err(err0("radio.bad_playlist"))
}

impl RadioSource {
    /// Connects in the background and waits (interruptibly) until a little audio is buffered.
    pub fn open(url: &str, on_title: Option<TitleSink>) -> Result<Self, String> {
        let generation = GENERATION.load(Ordering::SeqCst);
        let shared = Arc::new(Shared { buf: Mutex::new(Buf::default()), cv: Condvar::new(), stop: AtomicBool::new(false) });
        let (s, url) = (shared.clone(), url.to_string());
        std::thread::Builder::new()
            .name("radio".into())
            .spawn(move || pump(s, url, on_title))
            .map_err(|e| e.to_string())?;
        let source = Self { shared, generation };
        // Connect (10 + 10 s at most) plus a little audio, so decoding starts smoothly.
        let deadline = Instant::now() + Duration::from_secs(25);
        let mut b = source.shared.buf.lock().map_err(|e| e.to_string())?;
        while b.data.len() < PREBUFFER && !b.ended {
            if source.interrupted() {
                return Err(err0("radio.interrupted"));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            b = source.shared.cv.wait_timeout(b, left.min(SLICE)).map_err(|e| e.to_string())?.0;
        }
        if b.data.is_empty() {
            return Err(b.error.clone().unwrap_or_else(|| err0("radio.no_data")));
        }
        drop(b);
        Ok(source)
    }

    fn interrupted(&self) -> bool {
        GENERATION.load(Ordering::SeqCst) != self.generation
    }
}

fn pump(shared: Arc<Shared>, url: String, on_title: Option<TitleSink>) {
    let mut retries = 0;
    let mut first = true;
    let mut chunk = vec![0u8; 16 * 1024];
    let mut audio = Vec::with_capacity(chunk.len());
    let mut last_title: Option<String> = None;
    let fail = |e: String| {
        if let Ok(mut b) = shared.buf.lock() {
            b.error = Some(e);
        }
    };
    'outer: while !shared.stop.load(Ordering::SeqCst) {
        if !first {
            // Every reconnect counts until a connection works again; wait a little longer each time.
            retries += 1;
            if retries > RECONNECTS {
                fail(err0("radio.dropped"));
                break;
            }
            std::thread::sleep(Duration::from_secs(retries as u64));
            if shared.stop.load(Ordering::SeqCst) {
                break;
            }
        }
        let (mut reader, metaint) = match connect(&url) {
            Ok(c) => c,
            Err(e) => {
                // The first attempt fails at once (wrong address, offline); later ones retry.
                if first || retries >= RECONNECTS {
                    fail(e);
                    break;
                }
                continue;
            }
        };
        first = false;
        let mut icy = IcyParser::new(metaint);
        let mut received = 0usize;
        loop {
            if shared.stop.load(Ordering::SeqCst) {
                break 'outer;
            }
            let n = match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break, // dropped: reconnect
                Ok(n) => n,
            };
            received += n;
            if received >= HEALTHY {
                retries = 0;
            }
            audio.clear();
            icy.feed(&chunk[..n], &mut audio, |meta| {
                if let Some(title) = parse_stream_title(meta)
                    && last_title.as_deref() != Some(title.as_str())
                {
                    last_title = Some(title.clone());
                    if let Some(sink) = &on_title {
                        sink(title);
                    }
                }
            });
            let Ok(mut b) = shared.buf.lock() else { break 'outer };
            while b.data.len() + audio.len() > MAX_BUFFER && !shared.stop.load(Ordering::SeqCst) {
                b = match shared.cv.wait_timeout(b, Duration::from_millis(200)) {
                    Ok((b, _)) => b,
                    Err(_) => break 'outer,
                };
            }
            b.data.extend(audio.iter().copied());
            shared.cv.notify_all();
        }
    }
    if let Ok(mut b) = shared.buf.lock() {
        b.ended = true;
    }
    shared.cv.notify_all();
}

impl Read for RadioSource {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let deadline = Instant::now() + STALL;
        let mut b = self.shared.buf.lock().map_err(|_| std::io::Error::other("radio buffer"))?;
        while b.data.is_empty() {
            // Ended, or the player moved on while this stream was stalled.
            if b.ended || self.interrupted() {
                return Ok(0);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "radio stream stalled"));
            }
            b = self.shared.cv.wait_timeout(b, left.min(SLICE)).map_err(|_| std::io::Error::other("radio buffer"))?.0;
        }
        let n = out.len().min(b.data.len());
        for (o, v) in out.iter_mut().zip(b.data.drain(..n)) {
            *o = v;
        }
        self.shared.cv.notify_all();
        Ok(n)
    }
}

impl Seek for RadioSource {
    fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "live stream"))
    }
}

impl symphonia::core::io::MediaSource for RadioSource {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}

impl Drop for RadioSource {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_title() {
        assert_eq!(parse_stream_title(b"StreamTitle='Depeche Mode - Enjoy the Silence';StreamUrl='';\0\0").as_deref(), Some("Depeche Mode - Enjoy the Silence"));
        assert_eq!(parse_stream_title(b"StreamTitle='Rock 'n' Roll';").as_deref(), Some("Rock 'n' Roll"));
        assert_eq!(parse_stream_title(b"StreamTitle='';").as_deref(), None);
        assert_eq!(parse_stream_title(b"StreamTitle='K\xf6ln';").as_deref(), Some("Köln"));
    }

    #[test]
    fn playlists() {
        assert_eq!(playlist_entry("[playlist]\nNumberOfEntries=1\nFile1=http://a.example/stream\nTitle1=X").as_deref(), Some("http://a.example/stream"));
        assert_eq!(playlist_entry("#EXTM3U\n#EXTINF:-1,X\nhttps://b.example/live.mp3\n").as_deref(), Some("https://b.example/live.mp3"));
        assert_eq!(playlist_entry("nothing"), None);
    }

    #[test]
    fn icy_blocks_are_stripped_across_chunks() {
        // metaint 4: "abcd" + meta(len 1 → 16 bytes) + "efgh" + len 0 + "ij"
        let mut meta = b"StreamTitle='T';".to_vec();
        meta.resize(16, 0);
        let mut stream = b"abcd".to_vec();
        stream.push(1);
        stream.extend_from_slice(&meta);
        stream.extend_from_slice(b"efgh");
        stream.push(0);
        stream.extend_from_slice(b"ij");
        let mut p = IcyParser::new(4);
        let (mut audio, mut titles) = (Vec::new(), Vec::new());
        for piece in stream.chunks(3) {
            p.feed(piece, &mut audio, |m| titles.push(parse_stream_title(m)));
        }
        assert_eq!(audio, b"abcdefghij");
        assert_eq!(titles, vec![Some("T".to_string())]);
    }
}
