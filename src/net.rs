//! HTTP transport (reqwest with rustls and bundled webpki roots) and network
//! diagnostics. Request logs omit URL credentials, queries and fragments.

use crate::links::{self, IndexFailure};
use crate::util;
use reqwest::header::{HeaderMap, LOCATION};
use reqwest::{Client, StatusCode};
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use url::Url;

pub const HEADER_TIMEOUT: Duration = Duration::from_secs(25);
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);
pub const DOWNLOAD_HEADER_TIMEOUT: Duration = Duration::from_secs(50);
static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static WIKI_CLIENT: OnceLock<Client> = OnceLock::new();
static DOWNLOAD_CLIENT: OnceLock<Client> = OnceLock::new();

pub fn runtime() -> &'static Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("dmlive-net")
            .enable_all()
            .build()
            .expect("failed to start the network runtime")
    })
}

/// Runs a future on the shared network runtime. Must not be called from
/// inside the runtime itself.
pub fn block_on<F: std::future::Future>(f: F) -> F::Output {
    runtime().block_on(f)
}

fn build_client(compression: bool) -> Client {
    let builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(if compression { HEADER_TIMEOUT } else { DOWNLOAD_HEADER_TIMEOUT })
        .read_timeout(if compression { Duration::from_secs(30) } else { READ_TIMEOUT })
        .user_agent(links::AGENT)
        .gzip(compression)
        .deflate(compression);
    builder.build().expect("failed to build HTTP client")
}

pub fn wiki_client() -> &'static Client {
    WIKI_CLIENT.get_or_init(|| build_client(true))
}

pub fn download_client() -> &'static Client {
    DOWNLOAD_CLIENT.get_or_init(|| build_client(false))
}

/// Ordered log of HTTP activity for one operation.
#[derive(Clone, Debug)]
pub struct Diag {
    pub entries: Vec<String>,
    pub redirects: usize,
    pub http_status: Option<String>,
}

impl Default for Diag {
    fn default() -> Self {
        Diag { entries: Vec::new(), redirects: 0, http_status: None }
    }
}

impl Diag {
    pub fn new() -> Diag {
        Diag::default()
    }

    pub fn line(&mut self, s: impl Into<String>) {
        self.entries.push(s.into());
        if self.entries.len() > 400 {
            self.entries.drain(0..100);
        }
    }

    pub fn render(&self) -> String {
        self.entries.join("\n")
    }
}

pub fn status_line(status: StatusCode) -> String {
    match status.canonical_reason() {
        Some(r) => format!("HTTP {} {}", status.as_u16(), r),
        None => format!("HTTP {}", status.as_u16()),
    }
}

/// Runs the request error chain and classifies it. Returns a short message
/// for the UI, the complete chain (outermost first), and whether it is a TLS
/// failure.
pub fn classify_error(e: reqwest::Error) -> (String, Vec<String>, bool) {
    // reqwest includes the full URL in its Display implementation.
    let e = e.without_url();
    let mut chain: Vec<String> = Vec::new();
    chain.push(e.to_string());
    let mut source: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(&e);
    while let Some(err) = source {
        chain.push(err.to_string());
        source = err.source();
    }
    let joined = chain.join(" | ").to_ascii_lowercase();
    let tls = joined.contains("tls")
        || joined.contains("ssl")
        || joined.contains("certificate")
        || joined.contains("handshake")
        || joined.contains("webpki")
        || joined.contains("alert")
        || joined.contains("unknownissuer");
    let root = chain.last().cloned().unwrap_or_else(|| e.to_string());
    let short = if e.is_timeout() {
        format!("Request timed out: {root}")
    } else if tls {
        format!("TLS error: {root}")
    } else if e.is_connect() {
        format!("Connection failed: {root}")
    } else if e.is_body() || e.is_decode() {
        format!("Receiving the response failed: {root}")
    } else {
        root
    };
    (short, chain, tls)
}

// A paste or redirect can contain a signed query. Keep the host and path
// for troubleshooting, while leaving the actual request and queue untouched.
pub fn log_url(url: &Url) -> &str {
    if !url.username().is_empty() || url.password().is_some() || !url.has_host() {
        return "[URL omitted]";
    }
    &url[..url::Position::AfterPath]
}

/// Formats a diagnostics block for a failed HTTP operation.
pub fn render_failure(
    context: &str,
    url: &str,
    diag: &Diag,
    message: &str,
    chain: &[String],
    tls: bool,
    operation: &str,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{context}");
    let _ = writeln!(out, "Operation: {operation}");
    let request = Url::parse(url).ok();
    let _ = writeln!(out, "Request URL: {}", request.as_ref().map(log_url).unwrap_or("[invalid URL]"));
    let _ = writeln!(out, "Time: {}", util::format_local_long(util::now_ticks()));
    let _ = writeln!(out, "Network stack: reqwest + rustls (webpki-roots), HTTP/1.1");
    let _ = writeln!(out);
    let _ = writeln!(out, "Redirect history: {} redirect(s) followed", diag.redirects);
    if let Some(status) = &diag.http_status {
        let _ = writeln!(out, "HTTP status: {status}");
    }
    let _ = writeln!(out, "TLS error: {}", if tls { "yes" } else { "no" });
    let _ = writeln!(out, "Result: {message}");
    if !chain.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "Error chain (outermost first):");
        for (i, c) in chain.iter().enumerate() {
            let _ = writeln!(out, "  {}. {c}", i + 1);
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "Request log:");
    if diag.entries.is_empty() {
        let _ = writeln!(out, "  (no request was sent)");
    } else {
        for entry in &diag.entries {
            let _ = writeln!(out, "  {entry}");
        }
    }
    out
}

pub fn diagnostics_log_path() -> PathBuf {
    util::app_data_dir().join("diagnostics.log")
}

/// Appends a failure report to the diagnostics log, rotating at 512 KiB.
/// Failures only: normal operation writes nothing.
pub fn log_diagnostics(kind: &str, details: &str) {
    let dir = util::app_data_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("diagnostics.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 512 * 1024 {
            let _ = std::fs::rename(&path, dir.join("diagnostics.log.old"));
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let stamp = util::format_local_long(util::now_ticks());
        let _ = writeln!(f, "===== {stamp}  {kind} =====\n{details}");
    }
}

fn header_summary(headers: &HeaderMap) -> String {
    let mut parts = Vec::new();
    for name in ["server", "content-type", "content-length", "content-range", "etag", "last-modified"] {
        if let Some(v) = headers.get(name) {
            if let Ok(s) = v.to_str() {
                let s: String = s.chars().take(120).collect();
                parts.push(format!("{name}: {s}"));
            }
        }
    }
    parts.join("; ")
}

/// Fetches a wiki text resource with manual redirect handling and a size cap.
pub async fn fetch_wiki_text(address: &str) -> Result<(String, Diag), IndexFailure> {
    let (body, diag) = fetch_wiki_bytes(address).await?;
    let text = String::from_utf8(body)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    Ok((text, diag))
}

pub async fn fetch_wiki_bytes(address: &str) -> Result<(Vec<u8>, Diag), IndexFailure> {
    let mut diag = Diag::new();
    let mut uri = Url::parse(address).map_err(|e| IndexFailure {
        message: format!("Invalid wiki URL: {e}"),
        details: format!("Invalid wiki URL: {e}"),
    })?;
    let client = wiki_client();
    for _ in 0..5 {
        if !links::on_wiki(&uri) {
            let msg = "Unexpected wiki redirect.";
            let details = render_failure(
                "Wiki index request failed",
                address,
                &diag,
                msg,
                &[],
                false,
                "GET wiki index page",
            );
            return Err(IndexFailure { message: msg.into(), details });
        }
        diag.line(format!("GET {}", log_url(&uri)));
        let started = Instant::now();
        let req = client.get(uri.clone());
        let sent = tokio::time::timeout(HEADER_TIMEOUT, req.send()).await;
        let response = match sent {
            Err(_) => {
                let msg = "Request timed out after 25 s.";
                let chain = vec![format!("header timeout after {} s", HEADER_TIMEOUT.as_secs())];
                let details = render_failure("Wiki index request failed", address, &diag, msg, &chain, false, "GET wiki index page");
                return Err(IndexFailure { message: msg.into(), details });
            }
            Ok(Err(e)) => {
                let (short, chain, tls) = classify_error(e);
                let details = render_failure("Wiki index request failed", address, &diag, &short, &chain, tls, "GET wiki index page");
                return Err(IndexFailure { message: short, details });
            }
            Ok(Ok(r)) => r,
        };
        let elapsed = started.elapsed().as_millis();
        let status = response.status();
        diag.line(format!("  -> {} ({elapsed} ms)", status_line(status)));
        let hs = header_summary(response.headers());
        if !hs.is_empty() {
            diag.line(format!("     headers: {hs}"));
        }
        diag.http_status = Some(status_line(status));
        if (300..400).contains(&status.as_u16()) {
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            if location.is_empty() {
                let msg = "Unexpected wiki redirect.";
                let details = render_failure("Wiki index request failed", address, &diag, msg, &["redirect without Location header".into()], false, "GET wiki index page");
                return Err(IndexFailure { message: msg.into(), details });
            }
            let next = match uri.join(&location) {
                Ok(u) => u,
                Err(e) => {
                    let msg = "Unexpected wiki redirect.";
                    let details = render_failure("Wiki index request failed", address, &diag, msg, &[format!("invalid redirect location: {e}")], false, "GET wiki index page");
                    return Err(IndexFailure { message: msg.into(), details });
                }
            };
            diag.redirects += 1;
            diag.line(format!("  redirect {} -> {}", status.as_u16(), log_url(&next)));
            uri = next;
            continue;
        }
        if status != StatusCode::OK {
            let msg = format!("Unexpected index response: {}", status_line(status));
            let details = render_failure("Wiki index request failed", address, &diag, &msg, &[format!("unexpected HTTP status {}", status.as_u16())], false, "GET wiki index page");
            return Err(IndexFailure { message: msg, details });
        }
        let mut body: Vec<u8> = Vec::new();
        let mut response = response;
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    body.extend_from_slice(&chunk);
                    if body.len() > links::MAX_INDEX_DOCUMENT {
                        let msg = "Wiki response exceeded 8 MB.";
                        let details = render_failure("Wiki index request failed", address, &diag, msg, &[], false, "GET wiki index page");
                        return Err(IndexFailure { message: msg.into(), details });
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let (short, chain, tls) = classify_error(e);
                    let msg = format!("Receiving the index response failed: {short}");
                    let details = render_failure("Wiki index request failed", address, &diag, &msg, &chain, tls, "GET wiki index page");
                    return Err(IndexFailure { message: msg, details });
                }
            }
        }
        diag.line(format!("  received {} bytes", body.len()));
        return Ok((body, diag));
    }
    let msg = "Unexpected wiki redirect.";
    let details = render_failure("Wiki index request failed", address, &diag, msg, &["redirect limit (5) or non-wiki destination".into()], false, "GET wiki index page");
    Err(IndexFailure { message: msg.into(), details })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_omit_private_url_components() {
        let input = "https://example.invalid/x.zip?token=private#more";
        let url = Url::parse(input).unwrap();
        assert_eq!(log_url(&url), "https://example.invalid/x.zip");
        assert_eq!(url.as_str(), input);
        let text = render_failure("Failure", input, &Diag::new(), "Error", &[], false, "GET");
        assert!(!text.contains("private") && !text.contains("#more"));
        let login = Url::parse("https://user:private@example.invalid/x").unwrap();
        assert!(!log_url(&login).contains("private"));
        let mut headers = HeaderMap::new();
        headers.insert(LOCATION, input.parse().unwrap());
        assert!(!header_summary(&headers).contains("private"));
    }

    #[test]
    fn failure_rendering_contains_all_sections() {
        let mut d = Diag::new();
        d.line("GET https://example.invalid/x");
        d.line("  -> HTTP 302 Found (12 ms)");
        d.redirects = 1;
        d.http_status = Some("HTTP 302 Found".into());
        let text = render_failure(
            "Wiki index request failed",
            "https://example.invalid/x",
            &d,
            "TLS error: invalid peer certificate",
            &["error sending request".into(), "client error (Connect)".into(), "invalid peer certificate: UnknownIssuer".into()],
            true,
            "GET wiki index page",
        );
        assert!(text.contains("Redirect history: 1"));
        assert!(text.contains("HTTP status: HTTP 302 Found"));
        assert!(text.contains("TLS error: yes"));
        assert!(text.contains("3. invalid peer certificate: UnknownIssuer"));
        assert!(text.contains("GET https://example.invalid/x"));
    }
}
