//! Shared helpers for the integration tests: a loopback HTTP range server
//! and a small stored-ZIP writer.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const SIG_LOCAL: u32 = 0x0403_4b50;
pub const SIG_CENTRAL: u32 = 0x0201_4b50;
pub const SIG_EOCD: u32 = 0x0605_4b50;

/// Builds a ZIP archive with a single stored (uncompressed) entry.
pub fn stored_zip(name: &str, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut h = crc32fast::Hasher::new();
    h.update(data);
    let crc = h.finalize();
    let off = 0u32;
    out.extend_from_slice(&SIG_LOCAL.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0x800u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(data);
    let cd_off = out.len() as u32;
    out.extend_from_slice(&SIG_CENTRAL.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0x800u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&off.to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    let cd_size = (out.len() as u32) - cd_off;
    out.extend_from_slice(&SIG_EOCD.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

pub fn pseudo_random(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        for b in x.to_le_bytes() {
            if out.len() < len {
                out.push(b);
            }
        }
    }
    out
}

pub struct ServerState {
    pub no_ranges: AtomicBool,
    pub bad_range: AtomicBool,
    pub no_tag: AtomicBool,
    pub ignore_condition: AtomicBool,
    pub slow: AtomicBool,
    pub throttle_once: AtomicBool,
    pub stall_once: AtomicBool,
    pub bad_zip: AtomicBool,
    pub respond_416_probe: AtomicBool,
    pub gzip_encoding: AtomicBool,
    pub redirects: AtomicUsize,
    pub redirect_evil: AtomicBool,
    pub etag: Mutex<String>,
    pub traffic: AtomicUsize,
    pub segments: AtomicUsize,
    pub concurrent: AtomicUsize,
    pub peak: AtomicUsize,
    pub requests: AtomicUsize,
}

impl ServerState {
    fn new() -> ServerState {
        ServerState {
            no_ranges: AtomicBool::new(false),
            bad_range: AtomicBool::new(false),
            no_tag: AtomicBool::new(false),
            ignore_condition: AtomicBool::new(false),
            slow: AtomicBool::new(false),
            throttle_once: AtomicBool::new(false),
            stall_once: AtomicBool::new(false),
            bad_zip: AtomicBool::new(false),
            respond_416_probe: AtomicBool::new(false),
            gzip_encoding: AtomicBool::new(false),
            redirects: AtomicUsize::new(0),
            redirect_evil: AtomicBool::new(false),
            etag: Mutex::new("\"v1\"".into()),
            traffic: AtomicUsize::new(0),
            segments: AtomicUsize::new(0),
            concurrent: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            requests: AtomicUsize::new(0),
        }
    }
}

pub struct TestServer {
    pub port: u16,
    pub state: Arc<ServerState>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl TestServer {
    pub fn start(zip: Vec<u8>) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let state = Arc::new(ServerState::new());
        let stop = Arc::new(AtomicBool::new(false));
        let data = Arc::new(zip);
        let st = state.clone();
        let sp = stop.clone();
        let handle = thread::spawn(move || {
            loop {
                if sp.load(Ordering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        let st = st.clone();
                        let data = data.clone();
                        thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            serve(stream, data, st);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        TestServer { port, state, stop, handle: Some(handle) }
    }

    pub fn base_url(&self) -> url::Url {
        url::Url::parse(&format!("http://127.0.0.1:{}/", self.port)).unwrap()
    }

    pub fn reset_traffic(&self) {
        self.state.traffic.store(0, Ordering::SeqCst);
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn serve(stream: TcpStream, data: Arc<Vec<u8>>, state: Arc<ServerState>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let mut headers: HashMap<String, String> = HashMap::new();
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).unwrap_or(0) == 0 {
            break;
        }
        let t = h.trim_end();
        if t.is_empty() {
            break;
        }
        if let Some((k, v)) = t.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    state.requests.fetch_add(1, Ordering::SeqCst);
    let mut stream = stream;
    let len = data.len();

    // Redirect behaviour.
    if path == "/evil-redirect" {
        let head = "HTTP/1.1 302 Found\r\nLocation: https://evil.example/other.zip\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
        return;
    }
    let remaining = state.redirects.load(Ordering::SeqCst);
    if remaining > 0 && !path.starts_with("/final") {
        state.redirects.store(remaining - 1, Ordering::SeqCst);
        let loc = format!("/step{}", remaining);
        let head = format!("HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(head.as_bytes());
        return;
    }
    if state.redirect_evil.load(Ordering::SeqCst) {
        let head = "HTTP/1.1 302 Found\r\nLocation: https://evil.example/other.zip\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
        return;
    }
    let _ = method;
    if state.throttle_once.swap(false, Ordering::SeqCst) {
        let _ = stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 3\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }

    let mut range = false;
    let mut start = 0usize;
    let mut end = len.saturating_sub(1);
    if let Some(r) = headers.get("range") {
        if let Some(spec) = r.strip_prefix("bytes=") {
            if let Some((a, b)) = spec.split_once('-') {
                if let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>()) {
                    range = !state.no_ranges.load(Ordering::SeqCst);
                    if state.ignore_condition.load(Ordering::SeqCst) && headers.contains_key("if-range") {
                        range = false;
                    }
                    if range {
                        if state.respond_416_probe.load(Ordering::SeqCst) && a == 0 && b == 0 {
                            let head = format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                            let _ = stream.write_all(head.as_bytes());
                            return;
                        }
                        start = a.min(len.saturating_sub(1));
                        end = b.min(len.saturating_sub(1));
                    }
                }
            }
        }
    }
    if !range {
        start = 0;
        end = len.saturating_sub(1);
    }
    let count = if len == 0 { 0 } else { end - start + 1 };
    let mut head = format!(
        "HTTP/1.1 {}\r\nConnection: close\r\nContent-Length: {}\r\n",
        if range { "206 Partial Content" } else { "200 OK" },
        count
    );
    if !state.no_tag.load(Ordering::SeqCst) {
        let etag = state.etag.lock().unwrap().clone();
        head.push_str(&format!("ETag: {etag}\r\n"));
    }
    if range {
        let shown_start = if state.bad_range.load(Ordering::SeqCst) { start + 1 } else { start };
        head.push_str(&format!("Content-Range: bytes {shown_start}-{end}/{len}\r\n"));
    }
    if state.gzip_encoding.load(Ordering::SeqCst) {
        head.push_str("Content-Encoding: gzip\r\n");
    }
    head.push_str("\r\n");
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    if end > 0 {
        state.segments.fetch_add(1, Ordering::SeqCst);
    }
    let cur = state.concurrent.fetch_add(1, Ordering::SeqCst) + 1;
    state.peak.fetch_max(cur, Ordering::SeqCst);
    let bad = state.bad_zip.load(Ordering::SeqCst);
    let slow = state.slow.load(Ordering::SeqCst);
    let mut pos = start;
    while pos <= end {
        let n = (end - pos + 1).min(16384);
        let chunk: &[u8] = if bad { &[] } else { &data[pos..pos + n] };
        let ok = if bad {
            let zeros = vec![0u8; n];
            stream.write_all(&zeros)
        } else {
            stream.write_all(chunk)
        };
        if ok.is_err() {
            break;
        }
        state.traffic.fetch_add(n, Ordering::SeqCst);
        if n == 16384 && state.stall_once.swap(false, Ordering::SeqCst) {
            thread::sleep(dmlive_checker::net::READ_TIMEOUT + Duration::from_secs(1));
            break;
        }
        if slow {
            thread::sleep(Duration::from_millis(6));
        }
        pos += n;
    }
    state.concurrent.fetch_sub(1, Ordering::SeqCst);
}
