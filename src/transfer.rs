//! Resumable HTTP downloads and ZIP publication.

use crate::archive;
use crate::cancel::Cancel;
use crate::links::{on_wiki, valid_url};
use crate::net::{self, Diag};
use crate::state::Job;
use crate::util;
use reqwest::header::{
    CONTENT_ENCODING, CONTENT_RANGE, ETAG, IF_RANGE, LAST_MODIFIED, LOCATION, RANGE, REFERER,
};
use reqwest::{Response, StatusCode};
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use url::Url;

const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
// All download workers share one media host. A busy response slows the queue.
static COOLDOWN: Mutex<Option<Instant>> = Mutex::new(None);
const MIN_SPLIT: i64 = 512 * 1024;

#[derive(Debug)]
pub enum TransferError {
    Stopped,
    Aborted,
    Failed(String),
}

impl std::fmt::Display for TransferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl TransferError {
    pub fn message(&self) -> String {
        match self {
            TransferError::Stopped => "Paused".into(),
            TransferError::Aborted => "Aborted".into(),
            TransferError::Failed(m) => m.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct Failure {
    message: String,
    chain: Vec<String>,
    tls: bool,
    retry: bool,
}

impl Failure {
    fn local(message: impl Into<String>) -> Failure {
        Failure { message: message.into(), chain: Vec::new(), tls: false, retry: false }
    }
}

/// Live transfer state shared with the user interface.
pub struct TransferShared {
    job_id: String,
    extraction: Mutex<Option<(bool, bool)>>,
    stage: Mutex<String>,
    note: Mutex<String>,
    done: AtomicI64,
    total: AtomicI64,
    stop: Cancel,
    diag: Mutex<Option<String>>,
}

impl TransferShared {
    fn new(job_id: String, extract: bool, delete: bool) -> TransferShared {
        TransferShared {
            job_id,
            extraction: Mutex::new(Some((extract, delete))),
            stage: Mutex::new("Connecting".into()),
            note: Mutex::new(String::new()),
            done: AtomicI64::new(0),
            total: AtomicI64::new(0),
            stop: Cancel::new(),
            diag: Mutex::new(None),
        }
    }

    pub fn id(&self) -> String {
        self.job_id.clone()
    }

    /// Once the worker takes the options it owns the extraction through verification.
    pub fn set_extraction(&self, enabled: bool, delete: bool) -> bool {
        let Ok(mut options) = self.extraction.lock() else { return false };
        let Some(current) = options.as_mut() else { return false };
        *current = (enabled, enabled && delete && current.1);
        true
    }

    pub fn stage(&self) -> String {
        self.stage.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn note(&self) -> String {
        self.note.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn done(&self) -> i64 {
        self.done.load(Ordering::SeqCst)
    }

    pub fn total(&self) -> i64 {
        self.total.load(Ordering::SeqCst)
    }

    pub fn stopped(&self) -> bool {
        self.stop.is_cancelled()
    }

    pub fn pause(&self) {
        self.stop.cancel();
    }

    pub fn diag(&self) -> Option<String> {
        self.diag.lock().ok().and_then(|g| g.clone())
    }
}

struct Gap {
    position: AtomicI64,
    end: i64,
}

impl Gap {
    fn new(position: i64, end: i64) -> Gap {
        Gap { position: AtomicI64::new(position), end }
    }

    fn at(&self) -> i64 {
        self.position.load(Ordering::SeqCst)
    }

    fn store(&self, value: i64) {
        self.position.store(value, Ordering::SeqCst);
    }

    fn remaining(&self) -> i64 {
        self.end - self.at()
    }
}

struct Reply {
    status: u16,
    response: Response,
}

impl Reply {
    fn content_length(&self) -> i64 {
        self.response.content_length().map(|v| v as i64).unwrap_or(-1)
    }
}

pub struct Transfer {
    job: Job,
    count: usize,
    partial: PathBuf,
    map: PathBuf,
    published: PathBuf,
    shared: Arc<TransferShared>,
    endpoint: Option<Url>,
    diag: Mutex<Diag>,
    redirects: AtomicUsize,
    pending_failure: Mutex<Option<Failure>>,
}

fn validator(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let etag = headers.get(ETAG).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !etag.is_empty() && etag.starts_with('"') {
        return Some(etag.to_string());
    }
    let lm = headers.get(LAST_MODIFIED).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !lm.is_empty() {
        return Some(lm.to_string());
    }
    None
}

fn parse_content_range(v: &str) -> Option<(i64, i64, i64)> {
    let (first, rest) = v.split_once(' ')?;
    if !first.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range, total) = rest.split_once('/')?;
    let (a, b) = range.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !digits(a) || !digits(b) || !digits(total) {
        return None;
    }
    Some((a.parse().ok()?, b.parse().ok()?, total.parse().ok()?))
}

fn check_directory(path: &Path) -> Result<(), String> {
    let attrs = util::file_attrs(path).map_err(|e| e.to_string())?;
    if util::is_reparse(attrs) {
        return Err(format!("Unexpected link at {}", path.display()));
    }
    Ok(())
}

/// Removes a job's staging folder after verifying that it belongs to the job.
pub fn clear_work(job: &Job) -> Result<(), String> {
    job.validate()?;
    let work = job.work();
    if !work.exists() {
        return Ok(());
    }
    job.check_destination()?;
    check_directory(&work)?;
    let owner = work.join("owner");
    let owned = fs::read_to_string(&owner).map(|s| s == job.id).unwrap_or(false);
    if !owned {
        return Err("Unrecognized temporary folder.".into());
    }
    for n in ["data.part", "ranges", "published"] {
        let p = work.join(n);
        match fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let count = fs::read_dir(&work).map_err(|e| e.to_string())?.count();
    if count == 1 {
        fs::remove_file(&owner).map_err(|e| e.to_string())?;
        fs::remove_dir(&work).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn write_bin_string(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let mut len = bytes.len();
    loop {
        let mut b = (len & 0x7f) as u8;
        len >>= 7;
        if len != 0 {
            b |= 0x80;
        }
        out.push(b);
        if len == 0 {
            break;
        }
    }
    out.extend_from_slice(bytes);
}

fn read_bin_string(data: &[u8], pos: &mut usize) -> Option<String> {
    let mut len: usize = 0;
    let mut shift = 0;
    loop {
        if *pos >= data.len() || shift > 28 {
            return None;
        }
        let b = data[*pos];
        *pos += 1;
        len |= ((b & 0x7f) as usize) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    if *pos + len > data.len() {
        return None;
    }
    let s = String::from_utf8(data[*pos..*pos + len].to_vec()).ok()?;
    *pos += len;
    Some(s)
}

fn parse_map(data: &[u8], url: &str, tag: &str, total: i64) -> Option<Vec<Gap>> {
    let mut pos = 0usize;
    if read_bin_string(data, &mut pos)? != url {
        return None;
    }
    if read_bin_string(data, &mut pos)? != tag {
        return None;
    }
    let take64 = |data: &[u8], pos: &mut usize| -> Option<i64> {
        if *pos + 8 > data.len() {
            return None;
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&data[*pos..*pos + 8]);
        *pos += 8;
        Some(i64::from_le_bytes(b))
    };
    if take64(data, &mut pos)? != total {
        return None;
    }
    if pos + 4 > data.len() {
        return None;
    }
    let n = i32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
    pos += 4;
    if !(0..=10000).contains(&n) {
        return None;
    }
    let mut gaps = Vec::with_capacity(n as usize);
    let mut last = 0i64;
    for _ in 0..n {
        let a = take64(data, &mut pos)?;
        let b = take64(data, &mut pos)?;
        if a < last || b > total || b <= a {
            return None;
        }
        gaps.push(Gap::new(a, b));
        last = b;
    }
    if pos != data.len() {
        return None;
    }
    Some(gaps)
}

async fn wait_abort(abort: Option<&Cancel>) {
    match abort {
        Some(a) => a.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

impl Transfer {
    pub fn new(job: &Job, connections: i32) -> Arc<Transfer> {
        Transfer::build(job, connections, None)
    }

    /// Test helper: maps every request onto a local endpoint after the normal
    /// URL checks, like the test transport in the reference test suite.
    pub fn with_endpoint(job: &Job, connections: i32, endpoint: Option<Url>) -> Arc<Transfer> {
        Transfer::build(job, connections, endpoint)
    }

    fn build(job: &Job, connections: i32, endpoint: Option<Url>) -> Arc<Transfer> {
        let mut snapshot = job.clone();
        snapshot.active = None;
        snapshot.message = None;
        if !job.local_only { snapshot.size = 0; }
        snapshot.partial = 0;
        snapshot.speed = 0.0;
        snapshot.last_bytes = 0;
        snapshot.last_time = 0;
        snapshot.diag = None;
        let shared = Arc::new(TransferShared::new(snapshot.id.clone(), snapshot.extract, snapshot.delete_zip));
        let work = snapshot.work();
        let count = connections.clamp(1, 5) as usize;
        Arc::new(Transfer {
            job: snapshot.clone(),
            count,
            partial: work.join("data.part"),
            map: work.join("ranges"),
            published: work.join("published"),
            shared,
            endpoint,
            diag: Mutex::new(Diag::new()),
            redirects: AtomicUsize::new(0),
            pending_failure: Mutex::new(None),
        })
    }

    pub fn shared(&self) -> Arc<TransferShared> {
        self.shared.clone()
    }

    pub fn pause(&self) {
        self.shared.pause();
    }

    fn set_stage(&self, s: &str) {
        if let Ok(mut g) = self.shared.stage.lock() {
            *g = s.to_string();
        }
    }

    fn set_note(&self, s: &str) {
        if let Ok(mut g) = self.shared.note.lock() {
            *g = s.to_string();
        }
    }

    fn diag_line(&self, s: impl Into<String>) {
        if let Ok(mut g) = self.diag.lock() {
            g.line(s);
        }
    }

    fn record_failure(&self, f: Failure) {
        if let Ok(mut g) = self.pending_failure.lock() {
            if g.is_none() {
                *g = Some(f);
            }
        }
    }

    fn fail(&self, msg: impl Into<String>) -> TransferError {
        TransferError::Failed(msg.into())
    }

    fn net_fail(&self, short: String, chain: Vec<String>, tls: bool, retry: bool) -> TransferError {
        self.diag_line(format!("  error: {short}"));
        self.record_failure(Failure { message: short.clone(), chain, tls, retry });
        TransferError::Failed(short)
    }

    fn transport_error(&self, e: reqwest::Error) -> TransferError {
        let transient = e.is_timeout() || e.is_body() || e.is_decode() || e.is_connect();
        let (short, chain, tls) = net::classify_error(e);
        let interrupted = chain.iter().any(|s| {
            s.contains("close_notify") || s.to_ascii_lowercase().contains("unexpected eof")
        });
        self.net_fail(short, chain, tls, interrupted || (transient && !tls))
    }

    fn http_fail(&self, reply: &Reply) -> TransferError {
        let status = StatusCode::from_u16(reply.status).ok();
        let line = status.map(net::status_line).unwrap_or_else(|| format!("HTTP {}", reply.status));
        let reason = status.and_then(|s| s.canonical_reason()).unwrap_or("");
        if let Ok(mut g) = self.diag.lock() {
            g.http_status = Some(line.clone());
        }
        self.diag_line(format!("  HTTP status: {line}"));
        let message = format!("The remote server returned an error: ({}) {}.", reply.status, reason);
        if matches!(reply.status, 408 | 429 | 500 | 502 | 503 | 504) {
            let wait = reply.response.headers().get("retry-after");
            if wait.is_some() || reply.status == 429 {
                let seconds = match wait {
                    None => 30,
                    Some(raw) => match raw.to_str().ok().and_then(|s| s.parse::<u64>().ok()) {
                        Some(n) => n.min(86400),
                        None => return self.fail(format!("{message} Server requested a later retry. Check Retry-After before resuming.")),
                    }
                };
                if let Ok(mut until) = COOLDOWN.lock() {
                    let end = Instant::now() + Duration::from_secs(seconds);
                    *until = Some(until.map_or(end, |old| old.max(end)));
                }
            }
            return self.net_fail(message, vec![], false, true);
        }
        self.fail(message)
    }

    fn render_details(&self, failure: &Failure) -> String {
        let mut diag = self.diag.lock().map(|g| g.clone()).unwrap_or_default();
        diag.redirects = self.redirects.load(Ordering::SeqCst);
        let mut text = net::render_failure(
            &format!("Download failed: {}", self.job.name),
            &self.job.url,
            &diag,
            &failure.message,
            &failure.chain,
            failure.tls,
            "GET ZIP package",
        );
        let target_line = format!("Target file: {}\n", self.job.target().display());
        if let Some(nl) = text.find('\n') {
            text.insert_str(nl + 1, &target_line);
        }
        text
    }

    /// Runs the whole job: download, validation, publication, extraction.
    pub fn run(self: &Arc<Self>) -> Result<(), TransferError> {
        let result = self.run_inner();
        if let Err(TransferError::Failed(msg)) = &result {
            let failure = self
                .pending_failure
                .lock()
                .ok()
                .and_then(|mut g| g.take())
                .filter(|f| f.message == *msg)
                .unwrap_or_else(|| Failure::local(msg.clone()));
            let details = self.render_details(&failure);
            if let Ok(mut g) = self.shared.diag.lock() {
                *g = Some(details);
            }
        }
        result
    }

    fn run_inner(self: &Arc<Self>) -> Result<(), TransferError> {
        let target = self.job.target();
        if self.job.local_only {
            self.shared.total.store(self.job.size, Ordering::SeqCst);
            self.shared.done.store(self.job.size, Ordering::SeqCst);
            self.job.validate().map_err(|m| self.fail(m))?;
            self.job.check_destination().map_err(|m| self.fail(m))?;
            check_directory(&target).map_err(|m| self.fail(m))?;
            let meta = fs::metadata(&target).map_err(|e| self.fail(e.to_string()))?;
            if !meta.is_file() || meta.len() as i64 != self.job.size {
                return Err(self.fail("The saved ZIP has changed. Check the file on disk."));
            }
            self.set_stage("Extracting");
            archive::extract(&target, &self.job.folder(), Path::new(&self.job.root),
                &self.shared.stop, &mut |s| self.set_note(s))?;
            self.set_note("Extracted · original ZIP retained");
            return Ok(());
        }
        self.prepare().map_err(|m| self.fail(m))?;
        if target.exists() {
            check_directory(&target).map_err(|m| self.fail(m))?;
            let tlen = fs::metadata(&target).map_err(|e| self.fail(e.to_string()))?.len();
            let published_ok = self.published.exists()
                && !self.partial.exists()
                && fs::read_to_string(&self.published).map(|s| s == tlen.to_string()).unwrap_or(false);
            if !published_ok {
                return Err(self.fail("File already exists. Nothing was overwritten."));
            }
            self.shared.total.store(tlen as i64, Ordering::SeqCst);
            self.shared.done.store(tlen as i64, Ordering::SeqCst);
        } else {
            net::block_on(self.download_with_retry())?;
        }
        self.set_note("ZIP saved");
        let (extract, delete_zip) = self.shared.extraction.lock().ok()
            .and_then(|mut slot| slot.take()).unwrap_or((self.job.extract, false));
        if extract {
            if self.shared.stop.is_cancelled() {
                return Err(TransferError::Stopped);
            }
            self.job.check_destination().map_err(|m| self.fail(m))?;
            self.set_stage("Extracting");
            let shared = self.shared.clone();
            let mut progress = |s: &str| {
                if let Ok(mut g) = shared.note.lock() {
                    *g = s.to_string();
                }
            };
            let work = self.job.work();
            match archive::extract_download(&target, &self.job.folder(), &work, &self.shared.stop, &mut progress, delete_zip) {
                Ok(()) if delete_zip => self.set_note("Files verified · ZIP deleted"),
                Ok(()) => self.set_note("Extracted · original ZIP retained"),
                Err(e) => return Err(e),
            }
        }
        let _ = clear_work(&self.job);
        Ok(())
    }

    fn prepare(&self) -> Result<(), String> {
        self.job.validate()?;
        self.job.prepare_destination()?;
        let root = PathBuf::from(&self.job.root);
        if !root.is_dir() {
            return Err("Download folder is offline or missing.".into());
        }
        let work = self.job.work();
        let owner = work.join("owner");
        if !work.exists() {
            fs::create_dir(&work).map_err(|e| e.to_string())?;
            check_directory(&work)?;
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&owner)
                .map_err(|e| e.to_string())?;
            f.write_all(self.job.id.as_bytes()).map_err(|e| e.to_string())?;
        }
        check_directory(&work)?;
        let owned = fs::read_to_string(&owner).map(|s| s == self.job.id).unwrap_or(false);
        if !owned {
            return Err("Unrecognized staging folder.".into());
        }
        for f in [&self.map, &self.partial, &self.published] {
            if f.exists() {
                check_directory(f)?;
            }
        }
        Ok(())
    }

    async fn download_with_retry(self: &Arc<Self>) -> Result<(), TransferError> {
        let mut lanes = self.count;
        const RETRIES: u32 = 4;
        for attempt in 0..=RETRIES {
            let result = self.download(lanes).await;
            if attempt == RETRIES || !matches!(&result, Err(TransferError::Failed(_))) {
                return result;
            }
            // All range workers have joined and checkpointed. Re-probe the
            // validator before reusing bytes and lower pressure on a slow server.
            let retry = self.pending_failure.lock().ok().is_some_and(|mut slot| {
                slot.take_if(|f| f.retry).is_some()
            });
            if !retry { return result; }
            lanes = (lanes / 2).max(1);
            self.set_stage("Retrying");
            self.set_note(&format!("Connection interrupted. Retry {} of {RETRIES}.", attempt + 1));
            self.diag_line(format!("Transient failure, retry {} with {lanes} connection(s)", attempt + 1));
            tokio::select! {
                _ = self.shared.stop.cancelled() => return Err(TransferError::Stopped),
                _ = tokio::time::sleep(Duration::from_secs(2 << attempt)) => {}
            }
        }
        unreachable!()
    }

    async fn download(self: &Arc<Self>, lanes: usize) -> Result<(), TransferError> {
        let mut full = false;
        let mut tag: Option<String> = None;
        let reply = self.request(0, 0, None, None).await?;
        match reply.status {
            200 => {
                full = true;
                self.single(reply).await?;
            }
            416 => {}
            s if s >= 400 => return Err(self.http_fail(&reply)),
            206 => {
                let total = self.check_range(&reply, 0, 0)?;
                self.shared.total.store(total, Ordering::SeqCst);
                tag = validator(reply.response.headers());
                let mut resp = reply.response;
                let chunk = tokio::select! {
                    _ = self.shared.stop.cancelled() => return Err(TransferError::Stopped),
                    r = resp.chunk() => r,
                };
                match chunk {
                    Ok(Some(_)) => {}
                    Ok(None) => return Err(self.fail("Unexpected end of response.")),
                    Err(e) => {
                        if self.shared.stop.is_cancelled() {
                            return Err(TransferError::Stopped);
                        }
                        return Err(self.transport_error(e));
                    }
                }
            }
            _ => return Err(self.fail("Unexpected byte range. Retry to recheck the package.")),
        }
        if !full {
            if tag.as_deref().unwrap_or("").is_empty() {
                let reply = self.request(-1, 0, None, None).await?;
                if reply.status >= 400 {
                    return Err(self.http_fail(&reply));
                }
                self.single(reply).await?;
            } else {
                self.ranges(tag.as_deref().unwrap(), lanes).await?;
            }
        }
        if self.shared.stop.is_cancelled() {
            return Err(TransferError::Stopped);
        }
        let total = self.shared.total.load(Ordering::SeqCst);
        let done = self.shared.done.load(Ordering::SeqCst);
        let plen = fs::metadata(&self.partial).map(|m| m.len() as i64).unwrap_or(-1);
        if total < 22 || done != total || plen != total {
            return Err(self.fail("Incomplete archive."));
        }
        self.set_stage("Checking ZIP");
        let partial = self.partial.clone();
        let check = tokio::task::spawn_blocking(move || archive::check(&partial)).await;
        match check {
            Ok(Ok(())) => {}
            Ok(Err(message)) => {
                let _ = fs::remove_file(&self.map);
                return Err(self.fail(message));
            }
            Err(_) => return Err(self.fail("ZIP check failed.")),
        }
        if self.shared.stop.is_cancelled() {
            return Err(TransferError::Stopped);
        }
        self.publish_zip(total)
    }

    fn publish_zip(&self, total:i64) -> Result<(),TransferError> {
        self.job.check_destination().map_err(|m| self.fail(m))?;
        fs::write(&self.published, total.to_string()).map_err(|e| self.fail(e.to_string()))?;
        // Never replace a ZIP that appeared while this download was in flight.
        use std::os::windows::ffi::OsStrExt;
        let wide = |path:&Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let source = wide(&self.partial);
        let target = wide(&self.job.target());
        if unsafe {windows_sys::Win32::Storage::FileSystem::MoveFileW(source.as_ptr(),target.as_ptr())} == 0 {
            let error = std::io::Error::last_os_error();
            let _ = fs::remove_file(&self.published);
            return Err(self.fail(format!("Could not save ZIP. {error}")));
        }
        Ok(())
    }

    async fn request(
        &self,
        start: i64,
        end: i64,
        tag: Option<&str>,
        abort: Option<&Cancel>,
    ) -> Result<Reply, TransferError> {
        let original = Url::parse(&self.job.url).map_err(|_| self.fail("Invalid queue URL."))?;
        let mut target = original.clone();
        for _ in 0..6 {
            if self.shared.stop.is_cancelled() {
                return Err(TransferError::Stopped);
            }
            if abort.map_or(false, |a| a.is_cancelled()) {
                return Err(TransferError::Aborted);
            }
            if !valid_url(&target) || (on_wiki(&original) && !on_wiki(&target)) {
                return Err(self.fail("Unexpected download redirect."));
            }
            let mut effective = target.clone();
            if let Some(ep) = &self.endpoint {
                let mut pq = target.path().to_string();
                if let Some(q) = target.query() {
                    pq.push('?');
                    pq.push_str(q);
                }
                effective = ep.join(&pq).map_err(|_| self.fail("Invalid test endpoint."))?;
            }
            loop {
                let deadline = COOLDOWN.lock().ok().and_then(|g| *g);
                let Some(delay) = deadline.and_then(|t| t.checked_duration_since(Instant::now())) else { break };
                self.set_note(&format!("Server busy. Waiting {} s before retrying.", delay.as_secs()+1));
                tokio::select! {
                    _ = self.shared.stop.cancelled() => return Err(TransferError::Stopped),
                    _ = wait_abort(abort) => return Err(TransferError::Aborted),
                    _ = tokio::time::sleep(delay) => {}
                }
            }
            let mut rb = net::download_client().get(effective.clone());
            if on_wiki(&effective) {
                rb = rb.header(REFERER, "https://dmlive.wiki/");
            }
            if start >= 0 {
                rb = rb.header(RANGE, format!("bytes={start}-{end}"));
            }
            if let Some(v) = tag {
                rb = rb.header(IF_RANGE, v);
            }
            let mut line = format!("GET {}", net::log_url(&effective));
            if start >= 0 {
                line.push_str(&format!("  [Range: bytes={start}-{end}]"));
            }
            if let Some(v) = tag {
                line.push_str(&format!("  [If-Range: {v}]"));
            }
            self.diag_line(line);
            let started = Instant::now();
            enum SendResult {
                Done(Result<Response, reqwest::Error>),
                TimedOut,
                Stopped,
                Aborted,
            }
            let outcome = tokio::select! {
                _ = self.shared.stop.cancelled() => SendResult::Stopped,
                _ = wait_abort(abort) => SendResult::Aborted,
                r = tokio::time::timeout(net::DOWNLOAD_HEADER_TIMEOUT, rb.send()) => match r {
                    Err(_) => SendResult::TimedOut,
                    Ok(v) => SendResult::Done(v),
                },
            };
            let response = match outcome {
                SendResult::Stopped => return Err(TransferError::Stopped),
                SendResult::Aborted => return Err(TransferError::Aborted),
                SendResult::TimedOut => {
                    let chain = vec![format!("header timeout after {} s", net::DOWNLOAD_HEADER_TIMEOUT.as_secs())];
                    return Err(self.net_fail(format!("Request timed out after {} s.", net::DOWNLOAD_HEADER_TIMEOUT.as_secs()), chain, false, true));
                }
                SendResult::Done(Ok(r)) => r,
                SendResult::Done(Err(e)) => {
                    if self.shared.stop.is_cancelled() {
                        return Err(TransferError::Stopped);
                    }
                    return Err(self.transport_error(e));
                }
            };
            let elapsed = started.elapsed().as_millis();
            let status = response.status();
            self.diag_line(format!("  -> {} ({elapsed} ms)", net::status_line(status)));
            if let Ok(mut g) = self.diag.lock() {
                g.http_status = Some(net::status_line(status));
            }
            if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
                let loc = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                if loc.is_empty() {
                    return Err(self.fail("Redirect response has no Location header."));
                }
                let next = target.join(&loc).map_err(|_| self.fail("Invalid redirect location."))?;
                self.redirects.fetch_add(1, Ordering::SeqCst);
                self.diag_line(format!("  redirect {} -> {}", status.as_u16(), net::log_url(&next)));
                target = next;
                continue;
            }
            if let Some(enc) = response.headers().get(CONTENT_ENCODING) {
                let enc_str = enc.to_str().unwrap_or("").trim();
                if !enc_str.is_empty() && !enc_str.eq_ignore_ascii_case("identity") {
                    return Err(self.fail("Encoded ZIP response refused."));
                }
            }
            return Ok(Reply { status: status.as_u16(), response });
        }
        Err(self.fail("Too many redirects."))
    }

    fn check_range(&self, reply: &Reply, a: i64, b: i64) -> Result<i64, TransferError> {
        let bad = "Unexpected byte range. Retry to recheck the package.";
        if reply.status != 206 {
            return Err(self.fail(bad));
        }
        let cr = reply
            .response
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let (s, e, total) = match parse_content_range(cr) {
            Some(v) => v,
            None => return Err(self.fail(bad)),
        };
        if s != a || e != b || total <= b {
            return Err(self.fail(bad));
        }
        let cl = reply.content_length();
        if cl >= 0 && cl != b - a + 1 {
            return Err(self.fail(bad));
        }
        Ok(total)
    }

    async fn single(&self, reply: Reply) -> Result<(), TransferError> {
        if reply.status != 200 {
            return Err(self.fail("Expected a complete ZIP."));
        }
        let _ = fs::remove_file(&self.map);
        let _ = fs::remove_file(&self.partial);
        self.set_stage("Downloading");
        self.shared.done.store(0, Ordering::SeqCst);
        self.set_note("Single stream. This server requires a restart after pause.");
        let cl = reply.content_length();
        self.shared.total.store(cl, Ordering::SeqCst);
        let end = if cl < 0 { i64::MAX } else { cl };
        let gap = Gap::new(0, end);
        self.receive(reply.response, &gap, false, None).await?;
        if cl < 0 {
            let d = self.shared.done.load(Ordering::SeqCst);
            self.shared.total.store(d, Ordering::SeqCst);
        }
        Ok(())
    }

    async fn receive(
        &self,
        mut response: Response,
        gap: &Gap,
        range: bool,
        abort: Option<&Cancel>,
    ) -> Result<(), TransferError> {
        let mut opts = OpenOptions::new();
        opts.write(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        if !range {
            opts.create_new(true);
        }
        let mut dst = opts
            .open(&self.partial)
            .map_err(|e| self.fail(format!("Could not open partial data: {e}")))?;
        let mut pos = gap.at();
        dst.seek(SeekFrom::Start(pos as u64))
            .map_err(|e| self.fail(format!("Could not seek partial data: {e}")))?;
        while pos < gap.end {
            if self.shared.stop.is_cancelled() {
                return Err(TransferError::Stopped);
            }
            if abort.map_or(false, |a| a.is_cancelled()) {
                return Err(TransferError::Aborted);
            }
            let remaining = if gap.end == i64::MAX { usize::MAX } else { usize::try_from(gap.end - pos).unwrap_or(usize::MAX) };
            let chunk = tokio::select! {
                _ = self.shared.stop.cancelled() => return Err(TransferError::Stopped),
                _ = wait_abort(abort) => return Err(TransferError::Aborted),
                r = response.chunk() => r,
            };
            match chunk {
                Ok(Some(bytes)) => {
                    let n = bytes.len().min(remaining);
                    if n > 0 {
                        dst.write_all(&bytes[..n])
                            .map_err(|e| self.fail(format!("Could not write partial data: {e}")))?;
                        pos += n as i64;
                        gap.store(pos);
                        self.shared.done.fetch_add(n as i64, Ordering::SeqCst);
                    }
                    if n < bytes.len() || remaining == 0 {
                        break;
                    }
                }
                Ok(None) => {
                    if gap.end == i64::MAX {
                        break;
                    }
                    return Err(self.net_fail("Transfer interrupted. Resume to continue.".into(), vec![], false, true));
                }
                Err(e) => {
                    if self.shared.stop.is_cancelled() {
                        return Err(TransferError::Stopped);
                    }
                    if abort.map_or(false, |a| a.is_cancelled()) {
                        return Err(TransferError::Aborted);
                    }
                    return Err(self.transport_error(e));
                }
            }
        }
        Ok(())
    }

    fn load(&self, tag: &str) -> Result<Vec<Gap>, String> {
        let total = self.shared.total.load(Ordering::SeqCst);
        if self.map.exists()
            && self.partial.exists()
            && fs::metadata(&self.partial).map(|m| m.len() as i64 == total).unwrap_or(false)
        {
            if let Ok(bytes) = fs::read(&self.map) {
                if let Some(gaps) = parse_map(&bytes, &self.job.url, tag, total) {
                    return Ok(gaps);
                }
            }
        }
        let _ = fs::remove_file(&self.map);
        let _ = fs::remove_file(&self.partial);
        let f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.partial)
            .map_err(|e| e.to_string())?;
        f.set_len(total as u64).map_err(|e| e.to_string())?;
        Ok(vec![Gap::new(0, total)])
    }

    fn checkpoint(&self, gaps: &[Gap], tag: &str, file: &File) -> Result<(), String> {
        let mut data = Vec::new();
        let missing: Vec<(i64, i64)> = gaps
            .iter()
            .filter_map(|g| {
                let p = g.at();
                if p < g.end {
                    Some((p, g.end))
                } else {
                    None
                }
            })
            .collect();
        let total = self.shared.total.load(Ordering::SeqCst);
        file.sync_all().map_err(|e| e.to_string())?;
        write_bin_string(&mut data, &self.job.url);
        write_bin_string(&mut data, tag);
        data.extend_from_slice(&total.to_le_bytes());
        data.extend_from_slice(&(missing.len() as i32).to_le_bytes());
        for (a, b) in missing {
            data.extend_from_slice(&a.to_le_bytes());
            data.extend_from_slice(&b.to_le_bytes());
        }
        util::atomic_write(&self.map, false, |f| f.write_all(&data)).map_err(|e| e.to_string())
    }

    async fn range_request(
        &self,
        from: i64,
        to: i64,
        tag: &str,
        gap: &Gap,
        abort: &Cancel,
    ) -> Result<(), TransferError> {
        let reply = self.request(from, to, Some(tag), Some(abort)).await?;
        if reply.status >= 400 {
            return Err(self.http_fail(&reply));
        }
        let total = self.shared.total.load(Ordering::SeqCst);
        let range_total = self.check_range(&reply, from, to)?;
        let changed = range_total != total
            || validator(reply.response.headers()).map_or(false, |v| v != tag);
        if changed {
            return Err(self.fail("The remote ZIP changed. Retry to start a new transfer."));
        }
        self.receive(reply.response, gap, true, Some(abort)).await
    }

    async fn ranges(self: &Arc<Self>, tag: &str, limit: usize) -> Result<(), TransferError> {
        let mut gaps = self.load(tag).map_err(|m| self.fail(m))?;
        let total = self.shared.total.load(Ordering::SeqCst);
        let received: i64 = gaps.iter().map(|g| g.end - g.at()).sum();
        self.shared.done.store(total - received, Ordering::SeqCst);
        // Repartition only bytes that have not yet been received, including
        // after a change in the connection count.
        while gaps.len() < limit && !gaps.is_empty() {
            let mut best = 0usize;
            for i in 1..gaps.len() {
                if gaps[i].remaining() > gaps[best].remaining() {
                    best = i;
                }
            }
            if gaps[best].remaining() < MIN_SPLIT {
                break;
            }
            let p = gaps[best].at();
            let e = gaps[best].end;
            let mid = p + (e - p) / 2;
            gaps[best].end = mid;
            gaps.insert(best + 1, Gap::new(mid, e));
        }
        let lanes = limit.min(gaps.len());
        self.set_stage("Downloading");
        self.set_note(&format!(
            "{} connection{} · byte ranges supported",
            lanes,
            if lanes == 1 { "" } else { "s" }
        ));
        let file = OpenOptions::new()
            .write(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&self.partial)
            .map_err(|e| self.fail(e.to_string()))?;
        self.checkpoint(&gaps, tag, &file).map_err(|e| self.fail(e))?;
        let gaps = Arc::new(gaps);
        let next = Arc::new(AtomicUsize::new(0));
        let abort = Arc::new(Cancel::new());
        let mut set: JoinSet<()> = JoinSet::new();
        for _ in 0..lanes {
            let this = self.clone();
            let gaps = gaps.clone();
            let next = next.clone();
            let abort = abort.clone();
            let tag = tag.to_string();
            set.spawn(async move {
                loop {
                    if this.shared.stop.is_cancelled() || abort.is_cancelled() {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= gaps.len() {
                        break;
                    }
                    let gap = &gaps[i];
                    let from = gap.at();
                    let to = gap.end - 1;
                    if from > to {
                        continue;
                    }
                    match this.range_request(from, to, &tag, gap, abort.as_ref()).await {
                        Ok(()) => {}
                        Err(TransferError::Stopped) | Err(TransferError::Aborted) => break,
                        Err(TransferError::Failed(message)) => {
                            if !this.shared.stop.is_cancelled() {
                                this.record_failure(Failure::local(message));
                                abort.cancel();
                            }
                            break;
                        }
                    }
                }
            });
        }
        loop {
            if set.is_empty() {
                break;
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(4000)) => {
                    let _ = self.checkpoint(&gaps, tag, &file);
                }
                joined = set.join_next() => {
                    if let Some(Err(e)) = joined {
                        if !self.shared.stop.is_cancelled() {
                            self.record_failure(Failure::local(format!("Download worker failed: {e}")));
                            abort.cancel();
                        }
                    }
                }
            }
        }
        let _ = self.checkpoint(&gaps, tag, &file);
        drop(file);
        if self.shared.stop.is_cancelled() {
            return Err(TransferError::Stopped);
        }
        if let Some(message) = self
            .pending_failure
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|f| f.message.clone()))
        {
            return Err(TransferError::Failed(message));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_parsing() {
        assert_eq!(parse_content_range("bytes 0-0/123"), Some((0, 0, 123)));
        assert_eq!(parse_content_range("Bytes 5-9/10"), Some((5, 9, 10)));
        assert_eq!(parse_content_range("bytes 0-0/*"), None);
        assert_eq!(parse_content_range("items 0-0/3"), None);
        assert_eq!(parse_content_range("bytes 0-0/3 "), None);
        assert_eq!(parse_content_range("bytes -1-2/3"), None);
    }

    #[test]
    fn checkpoint_map_round_trip_is_binarywriter_compatible() {
        let mut data = Vec::new();
        write_bin_string(&mut data, "https://media.dmlive.wiki/downloads/a%20b.zip");
        write_bin_string(&mut data, "\"v1\"");
        data.extend_from_slice(&1000i64.to_le_bytes());
        data.extend_from_slice(&2i32.to_le_bytes());
        data.extend_from_slice(&0i64.to_le_bytes());
        data.extend_from_slice(&400i64.to_le_bytes());
        data.extend_from_slice(&600i64.to_le_bytes());
        data.extend_from_slice(&1000i64.to_le_bytes());
        let gaps = parse_map(&data, "https://media.dmlive.wiki/downloads/a%20b.zip", "\"v1\"", 1000).unwrap();
        assert_eq!(gaps.len(), 2);
        assert_eq!(gaps[0].at(), 0);
        assert_eq!(gaps[0].end, 400);
        assert_eq!(gaps[1].at(), 600);
        assert_eq!(gaps[1].end, 1000);
        // 7-bit length prefix for the first string (the URL).
        assert_eq!(data[0] as usize, "https://media.dmlive.wiki/downloads/a%20b.zip".len());
        assert!(parse_map(&data, "other", "\"v1\"", 1000).is_none());
        let mut bad = data.clone();
        bad.push(0);
        assert!(parse_map(&bad, "https://media.dmlive.wiki/downloads/a%20b.zip", "\"v1\"", 1000).is_none());
    }

    #[test]
    fn tour_publication_refuses_a_late_conflict() {
        let root=std::env::temp_dir().join(crate::util::guid_hex());
        let tour=root.join("Tour");
        fs::create_dir_all(&tour).unwrap();
        let mut job=Job::new("https://media.dmlive.wiki/downloads/show.zip".into(),
            "show.zip".into(),tour.to_string_lossy().into_owned(),false);
        job.collection=Some(root.to_string_lossy().into_owned());
        let transfer=Transfer::new(&job,1);
        transfer.prepare().unwrap();
        fs::write(&transfer.partial,b"data").unwrap();
        fs::write(job.target(),b"keep").unwrap();
        assert!(transfer.publish_zip(4).is_err());
        assert_eq!(fs::read(job.target()).unwrap(),b"keep");
        assert!(!transfer.published.exists());
        fs::remove_file(job.target()).unwrap();
        transfer.publish_zip(4).unwrap();
        assert_eq!(fs::read(job.target()).unwrap(),b"data");
        assert!(!root.join("show.zip").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn concert_publication_keeps_the_zip_under_the_assigned_tour() {
        let root = std::env::temp_dir().join(crate::util::guid_hex());
        let tour = root.join("Tour");
        let show = tour.join("2024-04-08 Lanxess-Arena, Cologne, Germany");
        fs::create_dir_all(&tour).unwrap();
        let mut job = Job::new("https://media.dmlive.wiki/downloads/show.zip".into(),
            "show.zip".into(), show.to_string_lossy().into_owned(), false);
        job.collection = Some(root.to_string_lossy().into_owned());
        job.concert = true;
        let transfer = Transfer::new(&job, 1);
        transfer.prepare().unwrap();
        fs::write(&transfer.partial, b"data").unwrap();
        transfer.publish_zip(4).unwrap();
        assert_eq!(fs::read(show.join("show.zip")).unwrap(), b"data");
        assert!(!tour.join("show.zip").exists());
        assert!(!root.join("show.zip").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn validator_prefers_strong_etag() {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert(ETAG, "\"v1\"".parse().unwrap());
        h.insert(LAST_MODIFIED, "Sun, 27 Dec 2026 10:00:00 GMT".parse().unwrap());
        assert_eq!(validator(&h).as_deref(), Some("\"v1\""));
        h.insert(ETAG, "W/\"v1\"".parse().unwrap());
        assert_eq!(validator(&h).as_deref(), Some("Sun, 27 Dec 2026 10:00:00 GMT"));
        h.remove(LAST_MODIFIED);
        assert_eq!(validator(&h), None);
    }
}
