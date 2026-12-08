//! HTTP with manners: one request at a time per host, a pause between
//! requests, timeouts, size limits, Retry-After, redirects only between
//! allowed hosts.

use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::LibError;

/// Generic product identification (no personal data).
pub const USER_AGENT: &str = "Ferrite/0.1 (ZX Spectrum emulator)";

/// Minimum pause between two requests to the same host.
const MIN_INTERVAL: Duration = Duration::from_millis(250);
/// Wait at most this long on a Retry-After before giving up.
const MAX_RETRY_WAIT: u64 = 5;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub timeout: Duration,
    pub max_bytes: u64,
}

pub(crate) const API: Limits = Limits { timeout: Duration::from_secs(30), max_bytes: 16 << 20 };
pub(crate) const FILE: Limits = Limits { timeout: Duration::from_secs(120), max_bytes: 64 << 20 };
/// The ZXDB dump (27 MB in 2026) on a slow line.
pub(crate) const CATALOGUE: Limits = Limits { timeout: Duration::from_secs(3600), max_bytes: 256 << 20 };

pub(crate) struct Net {
    agent: ureq::Agent,
    /// Per host: when its last request finished. Held during a request so
    /// that requests to one host are sequential.
    gates: Mutex<HashMap<String, Arc<Mutex<Option<Instant>>>>>,
    /// Hosts redirects may lead to.
    allowed: Vec<String>,
    requests: AtomicU64,
    offline: AtomicBool,
    /// Minimum pause between any two requests, whatever the host (in ms;
    /// 0 = only the per-host pause). Held during a request when set.
    global_ms: AtomicU64,
    global_gate: Mutex<Option<Instant>>,
}

pub(crate) fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    Some(host.to_ascii_lowercase())
}

impl Net {
    pub fn new(allowed: Vec<String>) -> Net {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            // Redirects are followed by hand, to allowed hosts only.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(API.timeout))
            .build()
            .into();
        Net {
            agent,
            gates: Mutex::new(HashMap::new()),
            allowed,
            requests: AtomicU64::new(0),
            offline: AtomicBool::new(false),
            global_ms: AtomicU64::new(0),
            global_gate: Mutex::new(None),
        }
    }

    pub fn set_min_interval(&self, d: Duration) {
        self.global_ms.store(d.as_millis().min(u64::MAX as u128) as u64, Ordering::Relaxed);
    }

    pub fn set_offline(&self, offline: bool) {
        self.offline.store(offline, Ordering::Relaxed);
    }

    pub fn is_offline(&self) -> bool {
        self.offline.load(Ordering::Relaxed)
    }

    pub fn requests(&self) -> u64 {
        self.requests.load(Ordering::Relaxed)
    }

    fn gate(&self, host: &str) -> Arc<Mutex<Option<Instant>>> {
        let mut g = self.gates.lock().unwrap_or_else(|e| e.into_inner());
        g.entry(host.to_string()).or_default().clone()
    }

    /// GET `url`, following redirects to allowed hosts. 429/502/503/504 are
    /// retried once, after the Retry-After (at most 5 s) or 2 s.
    pub fn get(&self, url: &str, accept: &str, limits: Limits) -> Result<Vec<u8>, LibError> {
        self.fetch(url, accept, limits, Mode::Get(None)).map(|(b, _)| b)
    }

    /// GET with progress reports: `progress(bytes, total)` is called as the
    /// body arrives and cancels the download (`LibError::Cancelled`) when
    /// it returns false. Returns the body and the response's metadata.
    pub fn get_with_progress(
        &self,
        url: &str,
        limits: Limits,
        progress: &dyn Fn(u64, Option<u64>) -> bool,
    ) -> Result<(Vec<u8>, Meta), LibError> {
        self.fetch(url, "*/*", limits, Mode::Get(Some(progress)))
    }

    /// HEAD: the metadata of `url` (after redirects), no body.
    pub fn head(&self, url: &str, limits: Limits) -> Result<Meta, LibError> {
        self.fetch(url, "*/*", limits, Mode::Head).map(|(_, m)| m)
    }

    fn fetch(&self, url: &str, accept: &str, limits: Limits, mode: Mode) -> Result<(Vec<u8>, Meta), LibError> {
        if self.is_offline() {
            return Err(LibError::Network(format!("offline: {url} not fetched")));
        }
        let mut url = url.to_string();
        let mut retried = false;
        for _ in 0..4 {
            match self.get_once(&url, accept, limits, mode)? {
                Reply::Body(b, m) => return Ok((b, m)),
                Reply::Redirect(to) => {
                    let to = if to.starts_with('/') {
                        let base = url.split_once("://").map(|(s, r)| (s, r.split('/').next().unwrap_or("")));
                        match base {
                            Some((scheme, host)) => format!("{scheme}://{host}{to}"),
                            None => return Err(LibError::Network(format!("bad redirect from {url}"))),
                        }
                    } else {
                        to
                    };
                    let host = host_of(&to).unwrap_or_default();
                    if !self.allowed.contains(&host) || !(to.starts_with("https://") || to.starts_with("http://")) {
                        return Err(LibError::Network(format!("{url} redirects outside the allowed sites ({to})")));
                    }
                    url = to;
                }
                Reply::Busy { status, retry_after } => {
                    let wait = retry_after.unwrap_or(2);
                    if retried || wait > MAX_RETRY_WAIT {
                        return Err(LibError::Http { status, url, retry_after });
                    }
                    retried = true;
                    std::thread::sleep(Duration::from_secs(wait));
                }
            }
        }
        Err(LibError::Network(format!("too many redirects from {url}")))
    }

    fn get_once(&self, url: &str, accept: &str, limits: Limits, mode: Mode) -> Result<Reply, LibError> {
        let host = host_of(url).ok_or_else(|| LibError::Network(format!("bad URL {url}")))?;
        let gate = self.gate(&host);
        let mut last = gate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = *last {
            let since = t.elapsed();
            if since < MIN_INTERVAL {
                std::thread::sleep(MIN_INTERVAL - since);
            }
        }
        // All hosts together, when asked for: one request at a time, spaced
        // out from the end of the previous one.
        let global = Duration::from_millis(self.global_ms.load(Ordering::Relaxed));
        let mut global_last = (!global.is_zero()).then(|| self.global_gate.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(Some(t)) = global_last.as_deref() {
            let since = t.elapsed();
            if since < global {
                std::thread::sleep(global - since);
            }
        }
        self.requests.fetch_add(1, Ordering::Relaxed);
        let result = self.exchange(url, accept, limits, mode);
        *last = Some(Instant::now());
        if let Some(g) = global_last.as_deref_mut() {
            *g = Some(Instant::now());
        }
        result
    }

    fn exchange(&self, url: &str, accept: &str, limits: Limits, mode: Mode) -> Result<Reply, LibError> {
        let resp = if let Mode::Head = mode {
            self.agent.head(url).config().timeout_global(Some(limits.timeout)).build().header("Accept", accept).call()
        } else {
            self.agent.get(url).config().timeout_global(Some(limits.timeout)).build().header("Accept", accept).call()
        }
        .map_err(|e| net_error(url, e))?;
        let status = resp.status().as_u16();
        let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        match status {
            200..=299 => {}
            301 | 302 | 303 | 307 | 308 => {
                return match header("location") {
                    Some(to) => Ok(Reply::Redirect(to)),
                    None => Err(LibError::Http { status, url: url.to_string(), retry_after: None }),
                };
            }
            // Busy, or a gateway hiccup: one more try after a pause.
            429 | 502 | 503 | 504 => {
                let retry_after = header("retry-after").and_then(|s| s.trim().parse().ok());
                return Ok(Reply::Busy { status, retry_after });
            }
            404 | 410 => return Err(LibError::NotFound(url.to_string())),
            _ => return Err(LibError::Http { status, url: url.to_string(), retry_after: None }),
        }
        let meta = Meta {
            len: header("content-length").and_then(|s| s.trim().parse().ok()),
            etag: header("etag"),
            last_modified: header("last-modified"),
        };
        let mut body = Vec::new();
        let mut reader = resp.into_body().into_reader().take(limits.max_bytes + 1);
        match mode {
            Mode::Head => {}
            Mode::Get(None) => {
                reader.read_to_end(&mut body).map_err(|e| LibError::Network(format!("{url}: {e}")))?;
            }
            Mode::Get(Some(progress)) => {
                let mut chunk = vec![0u8; 64 << 10];
                loop {
                    let n = match reader.read(&mut chunk) {
                        Ok(n) => n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(LibError::Network(format!("{url}: {e}"))),
                    };
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..n]);
                    if !progress(body.len() as u64, meta.len) {
                        return Err(LibError::Cancelled);
                    }
                }
            }
        }
        if body.len() as u64 > limits.max_bytes {
            return Err(LibError::Parse(format!("{url}: response larger than {} bytes", limits.max_bytes)));
        }
        Ok(Reply::Body(body, meta))
    }
}

/// Response headers kept for the catalogue's update check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    pub len: Option<u64>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Clone, Copy)]
enum Mode<'a> {
    Get(Option<&'a dyn Fn(u64, Option<u64>) -> bool>),
    Head,
}

enum Reply {
    Body(Vec<u8>, Meta),
    Redirect(String),
    Busy { status: u16, retry_after: Option<u64> },
}

fn net_error(url: &str, e: ureq::Error) -> LibError {
    match e {
        ureq::Error::StatusCode(status) => LibError::Http { status, url: url.to_string(), retry_after: None },
        e => LibError::Network(format!("{url}: {e}")),
    }
}
