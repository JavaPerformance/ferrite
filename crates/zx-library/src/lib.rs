//! Game library for Ferrite: search the ZX Spectrum catalogue (ZXDB), show
//! details and screens, download titles whose distribution is permitted,
//! and pick the file and machine settings to play them with.
//!
//! **Sources.** The catalogue is a local copy of ZXDB when the user has
//! downloaded one (`download_catalogue`, on the user's click only; see
//! [`zxdb`]): search and details then run offline. Without it, the public
//! ZXInfo API is used, if it answers. Files always come from the mirrors.
//!
//! Every call blocks: call them from worker threads. A `Library` is `Send +
//! Sync`; share it with an `Arc`.
//!
//! **Distribution rule.** Files are downloaded only for entries whose ZXDB
//! availability is "Available", only if they are files of that entry, and
//! only from the ZXDB mirrors (spectrumcomputing.co.uk, worldofspectrum.net,
//! zxinfo.dk/media). Anything else is refused with
//! [`LibError::NotDistributable`], which carries the reason and the entry's
//! Spectrum Computing page. Details and screens can be shown for any entry.
//!
//! ```no_run
//! use zx_library::{Library, Query, MachineFilter};
//! let lib = Library::new("/tmp/ferrite-cache".into());
//! let page = lib.search(&Query { text: "horace".into(), machine: MachineFilter::Spectrum48K, ..Query::default() })?;
//! let entry = lib.details(&page.hits[0].id)?;
//! let settings = lib.recommended(&entry);
//! if let Some(file) = lib.best_file(&entry) {
//!     let dl = lib.download(&entry, file)?; // Err(NotDistributable) unless "Available"
//!     // machine.load_file(&dl.file_name, &dl.bytes)
//! }
//! # Ok::<(), zx_library::LibError>(())
//! ```

mod cache;
mod entry;
mod error;
mod net;
mod pick;
mod query;
mod sql;
pub mod zxdb;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};

pub use entry::{
    Availability, Cover, CoverSide, Entry, FileKind, GameFile, ImageFormat, Screen, ScreenKind, SearchPage, Summary,
    web_page,
};
pub use error::LibError;
pub use net::USER_AGENT;
pub use pick::{Settings, best_file, instructions, joystick, model, model_for_machine, needs, pokes, recommended};
pub use query::{DEFAULT_PAGE_SIZE, GENRE_TYPES, MAX_PAGE_SIZE, MAX_RESULTS, MachineFilter, Query, Sort};
pub use cache::DEFAULT_IMAGE_CAP;
pub use zxdb::{CATALOGUE_APPROX_MB, CATALOGUE_URL, CatalogueCheck, CatalogueInfo, Phase};

use cache::{Cache, GAME_TTL, SEARCH_TTL};
use net::Net;
use pick::mirror_path;

/// The public ZXInfo API.
pub const API_BASE: &str = "https://api.zxinfo.dk/v3";

/// Spectrum Computing, World of Spectrum Classic, ZXInfo media: the mirrors
/// of the ZXDB files, tried in this order.
const SC: &str = "https://spectrumcomputing.co.uk";
const WOS: &str = "https://worldofspectrum.net";
const ZXINFO_MEDIA: &str = "https://zxinfo.dk/media";

/// Bytes of a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenData {
    pub format: ImageFormat,
    pub bytes: Vec<u8>,
    /// Mirror path it came from.
    pub path: String,
}

/// A downloaded file.
#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    /// Name to give `Machine::load_file` (zips are unzipped by the machine).
    pub file_name: String,
    pub bytes: Vec<u8>,
    /// Served from the cache, no network access.
    pub from_cache: bool,
    /// The URL it was downloaded from, or the cache file.
    pub source: String,
}

pub struct Library {
    net: Net,
    cache: Cache,
    api_base: String,
    /// The API's random mode failed: use the fallback.
    random_broken: AtomicBool,
    /// Only GitHub, for the catalogue download (never for game files).
    cat_net: Net,
    /// The local catalogue, once loaded.
    catalogue: RwLock<Option<Arc<zxdb::Catalogue>>>,
    /// The cache has been looked at (load once, on first use); the error
    /// of that attempt.
    catalogue_tried: Mutex<Option<Option<LibError>>>,
    /// One catalogue job at a time.
    catalogue_job: Mutex<()>,
    /// Images that failed lately: not fetched again for a while.
    failed: Mutex<std::collections::HashMap<String, (std::time::Instant, LibError)>>,
}

/// How long a failed image fetch is remembered (missing / other errors).
const FAILED_MISSING: std::time::Duration = std::time::Duration::from_secs(600);
const FAILED_OTHER: std::time::Duration = std::time::Duration::from_secs(60);

/// Progress of a catalogue job (download, unpack, index), shared with the
/// UI; `cancel` stops the job.
#[derive(Debug, Default)]
pub struct CatalogueProgress {
    cancel: AtomicBool,
    phase: AtomicU8,
    done: AtomicU64,
    total: AtomicU64,
}

impl CatalogueProgress {
    pub fn new() -> CatalogueProgress {
        CatalogueProgress::default()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Forget a previous job's cancel and counts.
    pub fn reset(&self) {
        self.cancel.store(false, Ordering::Relaxed);
        self.set(Phase::Download, 0, 0);
    }

    /// Phase, bytes done, bytes in all (0: unknown).
    pub fn get(&self) -> (Phase, u64, u64) {
        let phase = match self.phase.load(Ordering::Relaxed) {
            0 => Phase::Download,
            1 => Phase::Read,
            _ => Phase::Index,
        };
        (phase, self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }

    fn set(&self, phase: Phase, done: u64, total: u64) {
        self.phase.store(
            match phase {
                Phase::Download => 0,
                Phase::Read => 1,
                Phase::Index => 2,
            },
            Ordering::Relaxed,
        );
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    fn report(&self, phase: Phase, done: u64, total: u64) -> bool {
        self.set(phase, done, total);
        !self.is_cancelled()
    }
}

/// splitmix64, seeded from std's randomly keyed hasher.
struct Rng(u64);

impl Rng {
    fn new() -> Rng {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
        Rng(h.finish())
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// "26600" / "0026600" -> "0026600".
fn normalize_id(id: &str) -> Option<String> {
    let id = id.trim();
    (!id.is_empty() && id.len() <= 7 && id.bytes().all(|b| b.is_ascii_digit())).then(|| format!("{id:0>7}"))
}

fn utf8(b: &[u8]) -> Result<&str, LibError> {
    std::str::from_utf8(b).map_err(|e| LibError::Parse(e.to_string()))
}

/// The mirrors serving a path.
fn mirror_urls(path: &str) -> Vec<String> {
    let bases: &[&str] = if path.starts_with("/zxscreens/") {
        &[ZXINFO_MEDIA]
    } else if path.starts_with("/zxdb/") {
        &[SC, ZXINFO_MEDIA]
    } else {
        &[SC, WOS, ZXINFO_MEDIA]
    };
    bases.iter().map(|b| format!("{b}{}", query::encode_path(path))).collect()
}

/// Reject error pages served with status 200.
fn plausible(path: &str, bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    if path.to_ascii_lowercase().ends_with(".zip") {
        return bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06");
    }
    let ext = entry::inner_extension(path);
    let head: Vec<u8> = bytes.iter().skip_while(|b| b.is_ascii_whitespace()).take(15).copied().collect();
    let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
    let html = head.starts_with("<!doctype html") || head.starts_with("<html");
    !html || ext == "html" || ext == "htm"
}

impl Library {
    /// A library using the public ZXInfo API; `cache_dir` is the platform
    /// cache directory chosen by the frontend (created when needed).
    pub fn new(cache_dir: PathBuf) -> Library {
        Library::with_api_base(cache_dir, API_BASE)
    }

    /// Another ZXInfo API instance (a local one, or a test server). Files
    /// still come from the ZXDB mirrors only.
    pub fn with_api_base(cache_dir: PathBuf, api_base: &str) -> Library {
        let mut allowed: Vec<String> = [
            "api.zxinfo.dk",
            "spectrumcomputing.co.uk",
            "www.spectrumcomputing.co.uk",
            "worldofspectrum.net",
            "www.worldofspectrum.net",
            "zxinfo.dk",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        if let Some(h) = net::host_of(api_base) {
            allowed.push(h);
        }
        let github = ["github.com", "raw.githubusercontent.com", "media.githubusercontent.com"];
        Library {
            net: Net::new(allowed),
            cat_net: Net::new(github.iter().map(|s| s.to_string()).collect()),
            cache: Cache::new(cache_dir),
            api_base: api_base.trim_end_matches('/').to_string(),
            random_broken: AtomicBool::new(false),
            catalogue: RwLock::new(None),
            catalogue_tried: Mutex::new(None),
            catalogue_job: Mutex::new(()),
            failed: Mutex::new(std::collections::HashMap::new()),
        }
    }

    // ---------------------------------------------------- local catalogue

    /// The local catalogue: loaded from the cache on first use (the index,
    /// rebuilt from the kept dump when it is missing, damaged or from
    /// another version). None when there is none.
    fn local(&self) -> Option<Arc<zxdb::Catalogue>> {
        if let Some(c) = self.catalogue.read().unwrap_or_else(|e| e.into_inner()).clone() {
            return Some(c);
        }
        let mut tried = self.catalogue_tried.lock().unwrap_or_else(|e| e.into_inner());
        if tried.is_none() {
            let r = self.load_from_cache();
            *tried = Some(r.err());
        }
        drop(tried);
        self.catalogue.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn load_from_cache(&self) -> Result<(), LibError> {
        let paths = zxdb::Paths::new(self.cache.root());
        let from_index = std::fs::read(&paths.index).ok().map(|b| zxdb::Catalogue::decode(&b));
        let cat = match from_index {
            Some(Ok(c)) => c,
            other => {
                if !paths.zip.is_file() {
                    return match other {
                        Some(Err(e)) => Err(e),
                        _ => Ok(()),
                    };
                }
                // Rebuild from the kept dump (another index version, or
                // damage). The ETag is lost: updates are then told by size.
                let mut cat = zxdb::build_from_zip(&paths.zip, None, &|_, _, _| true)?;
                self.write_index(&paths, &mut cat)?;
                cat
            }
        };
        *self.catalogue.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(cat));
        Ok(())
    }

    fn write_index(&self, paths: &zxdb::Paths, cat: &mut zxdb::Catalogue) -> Result<(), LibError> {
        cat.info.built = zxdb::now_secs();
        let bytes = cat.encode();
        cat.info.index_size = bytes.len() as u64;
        if !self.cache.write(&paths.index, &bytes) {
            return Err(LibError::Io(format!("cannot write {}", paths.index.display())));
        }
        Ok(())
    }

    /// Match titles from file names (title, year, publisher) to the local
    /// catalogue's entries (see `Catalogue::match_title`); None when there
    /// is no local catalogue.
    pub fn match_titles(&self, titles: &[(String, Option<u16>, String)]) -> Option<Vec<Option<String>>> {
        let cat = self.local()?;
        Some(titles.iter().map(|(t, y, p)| cat.match_title(t, *y, p)).collect())
    }

    /// The local catalogue's description (loading it if needed), or None
    /// when there is none.
    pub fn catalogue_info(&self) -> Option<CatalogueInfo> {
        self.local().map(|c| c.info.clone())
    }

    /// Why the catalogue in the cache could not be used (damaged and no
    /// dump to rebuild it from, unreadable...), if it could not.
    pub fn catalogue_error(&self) -> Option<LibError> {
        self.local();
        self.catalogue_tried.lock().unwrap_or_else(|e| e.into_inner()).clone().flatten()
    }

    /// Install a catalogue from a `ZXDB_mysql.sql.zip` on disk: it is read
    /// and indexed first, and only then replaces the current one (the zip
    /// is copied into the cache). Used after a download, and by tests and
    /// development tools to seed a cache without the network.
    pub fn install_catalogue(&self, zip: &Path, progress: &CatalogueProgress) -> Result<CatalogueInfo, LibError> {
        let _job = self.catalogue_job.lock().unwrap_or_else(|e| e.into_inner());
        self.install_locked(zip, None, progress)
    }

    fn install_locked(
        &self,
        zip: &Path,
        etag: Option<String>,
        progress: &CatalogueProgress,
    ) -> Result<CatalogueInfo, LibError> {
        let paths = zxdb::Paths::new(self.cache.root());
        let mut cat = zxdb::build_from_zip(zip, etag, &|p, d, t| progress.report(p, d, t))?;
        if progress.is_cancelled() {
            return Err(LibError::Cancelled);
        }
        std::fs::create_dir_all(&paths.dir).map_err(|e| LibError::Io(format!("{}: {e}", paths.dir.display())))?;
        if zip != paths.zip {
            let tmp = paths.dir.join(format!(".{}.{}.tmp", zxdb::ZIP_NAME, std::process::id()));
            let copied = std::fs::copy(zip, &tmp).and_then(|_| std::fs::rename(&tmp, &paths.zip));
            if let Err(e) = copied {
                let _ = std::fs::remove_file(&tmp);
                return Err(LibError::Io(format!("{}: {e}", paths.zip.display())));
            }
        }
        self.write_index(&paths, &mut cat)?;
        let info = cat.info.clone();
        *self.catalogue.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(cat));
        *self.catalogue_tried.lock().unwrap_or_else(|e| e.into_inner()) = Some(None);
        Ok(info)
    }

    /// Download ZXDB (`CATALOGUE_URL`, about 27 MB) and install it. Only
    /// call this when the user asked for it. The current catalogue stays
    /// until the new one is read and indexed; a cancel or a failure leaves
    /// it as it was.
    pub fn download_catalogue(&self, progress: &CatalogueProgress) -> Result<CatalogueInfo, LibError> {
        let _job = self.catalogue_job.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_offline() {
            return Err(LibError::Network("offline: the catalogue was not downloaded".into()));
        }
        let paths = zxdb::Paths::new(self.cache.root());
        let (bytes, meta) = self.cat_net.get_with_progress(CATALOGUE_URL, net::CATALOGUE, &|d, t| {
            progress.report(Phase::Download, d, t.unwrap_or(0))
        })?;
        std::fs::create_dir_all(&paths.dir).map_err(|e| LibError::Io(format!("{}: {e}", paths.dir.display())))?;
        let part = paths.dir.join(format!("{}.part", zxdb::ZIP_NAME));
        std::fs::write(&part, &bytes).map_err(|e| LibError::Io(format!("{}: {e}", part.display())))?;
        drop(bytes);
        let r = self.install_locked(&part, meta.etag, progress);
        if r.is_ok() {
            // The index is written; keep the dump under its own name.
            if let Err(e) = std::fs::rename(&part, &paths.zip) {
                let _ = std::fs::remove_file(&part);
                return Err(LibError::Io(format!("{}: {e}", paths.zip.display())));
            }
        } else {
            let _ = std::fs::remove_file(&part);
        }
        r
    }

    /// Ask GitHub whether a different catalogue is published (a HEAD
    /// request; nothing is downloaded). Only on the user's click.
    pub fn check_catalogue(&self) -> Result<CatalogueCheck, LibError> {
        let info = self.catalogue_info().ok_or_else(|| LibError::NotFound("no catalogue downloaded yet".into()))?;
        if self.is_offline() {
            return Err(LibError::Network("offline: cannot check for a newer catalogue".into()));
        }
        let meta = self.cat_net.head(CATALOGUE_URL, net::API)?;
        Ok(zxdb::compare(&info, meta.etag.as_deref(), meta.len))
    }

    /// Delete the downloaded dump and its index; the ZXInfo API is used
    /// again afterwards.
    pub fn remove_catalogue(&self) -> Result<(), LibError> {
        let _job = self.catalogue_job.lock().unwrap_or_else(|e| e.into_inner());
        let paths = zxdb::Paths::new(self.cache.root());
        *self.catalogue.write().unwrap_or_else(|e| e.into_inner()) = None;
        *self.catalogue_tried.lock().unwrap_or_else(|e| e.into_inner()) = Some(None);
        match std::fs::remove_dir_all(&paths.dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(LibError::Io(format!("{}: {e}", paths.dir.display()))),
        }
    }

    pub fn cache_dir(&self) -> &Path {
        self.cache.root()
    }

    /// Offline mode: everything is served from the cache (stale API
    /// responses included); what is not cached fails with
    /// `LibError::Network`. The distribution rule applies all the same.
    pub fn set_offline(&self, offline: bool) {
        self.net.set_offline(offline);
        self.cat_net.set_offline(offline);
    }

    pub fn is_offline(&self) -> bool {
        self.net.is_offline()
    }

    /// A minimum pause between any two network requests, whatever the host
    /// (batch jobs that fetch many files; the default is only the 250 ms
    /// pause per host). `Duration::ZERO` turns it off.
    pub fn set_min_interval(&self, interval: std::time::Duration) {
        self.net.set_min_interval(interval);
    }

    /// Network requests made so far (each mirror attempt counts).
    pub fn requests_made(&self) -> u64 {
        self.net.requests()
    }

    /// A JSON API response, parsed: a fresh cached copy, else the network
    /// (stored once it parses), else a stale copy when the network fails.
    fn cached_api<T>(
        &self,
        url: &str,
        path: &Path,
        ttl: std::time::Duration,
        parse: impl Fn(&[u8]) -> Result<T, LibError>,
    ) -> Result<T, LibError> {
        if let Some(b) = self.cache.read(path, Some(ttl))
            && let Ok(v) = parse(&b)
        {
            return Ok(v);
        }
        match self.net.get(url, "application/json", net::API) {
            Ok(body) => {
                let v = parse(&body)?;
                self.cache.write(path, &body);
                Ok(v)
            }
            Err(e @ (LibError::Network(_) | LibError::Http { .. })) => {
                self.cache.read(path, None).and_then(|b| parse(&b).ok()).ok_or(e)
            }
            Err(e) => Err(e),
        }
    }

    /// All local results from one filter and sort, if a catalogue is installed.
    pub fn browse_catalogue(&self, q: &Query) -> Option<zxdb::CatalogueMatches> {
        self.local().map(|catalogue| catalogue.browse(q))
    }

    /// One page of results.
    pub fn search(&self, q: &Query) -> Result<SearchPage, LibError> {
        if let Some(cat) = self.local() {
            return Ok(cat.search(q));
        }
        self.search_remote(q)
    }

    /// Read a page from the same ZXInfo source as an ongoing remote search.
    pub fn search_remote(&self, q: &Query) -> Result<SearchPage, LibError> {
        let size = q.effective_page_size();
        if (q.page as u64 + 1) * size as u64 > MAX_RESULTS {
            return Err(LibError::NotFound(format!(
                "only the first {MAX_RESULTS} results can be listed: narrow the search"
            )));
        }
        let url = q.url(&self.api_base, false);
        let path = self.cache.search(&url);
        let mut page = self.cached_api(&url, &path, SEARCH_TTL, |b| SearchPage::from_json(utf8(b)?, q.page, size))?;
        if q.sort == Sort::Score {
            page.hits.sort_by(|a, b| b.score.unwrap_or(-1.0).total_cmp(&a.score.unwrap_or(-1.0)));
        }
        Ok(page)
    }

    /// Up to 10 random entries matching the query's filters (text, machine,
    /// genre, years, availability), from the API's random mode. When that
    /// fails on the server (5xx), a random page
    /// of the ordinary search is used instead (cached like any search).
    pub fn random(&self, q: &Query, count: u32) -> Result<Vec<Summary>, LibError> {
        let count = count.clamp(1, 10);
        if let Some(cat) = self.local() {
            let mut rng = Rng::new();
            return Ok(cat.random(q, count, || rng.next()));
        }
        let q = Query { page_size: count, page: 0, ..q.clone() };
        if !self.random_broken.load(Ordering::Relaxed) {
            let url = q.url(&self.api_base, true);
            match self.net.get(&url, "application/json", net::API) {
                Ok(body) => return Ok(SearchPage::from_json(utf8(&body)?, 0, count)?.hits),
                Err(LibError::Http { status, .. }) if status >= 500 => {
                    self.random_broken.store(true, Ordering::Relaxed)
                }
                Err(e) => return Err(e),
            }
        }
        let mut rng = Rng::new();
        let first = self.search(&q)?;
        let pages = first.total.min(MAX_RESULTS) / count as u64;
        let mut hits =
            if pages > 1 { self.search(&Query { page: (rng.next() % pages) as u32, ..q })?.hits } else { first.hits };
        for i in (1..hits.len()).rev() {
            hits.swap(i, (rng.next() % (i as u64 + 1)) as usize);
        }
        Ok(hits)
    }

    /// The full record of an entry ("26600" or "0026600"), cached on disk.
    pub fn details(&self, id: &str) -> Result<Entry, LibError> {
        let id = normalize_id(id).ok_or_else(|| LibError::NotFound(format!("invalid entry id {id:?}")))?;
        if let Some(cat) = self.local() {
            return cat.details(&id);
        }
        let path = self.cache.game(&id);
        let parse = |b: &[u8]| -> Result<Entry, LibError> {
            let e = Entry::from_json(utf8(b)?)?;
            if e.id != id {
                return Err(LibError::Parse(format!("asked for entry {id}, got {}", e.id)));
            }
            Ok(e)
        };
        let url = format!("{}/games/{id}?mode=full", self.api_base);
        self.cached_api(&url, &path, GAME_TTL, parse).map_err(|e| match e {
            LibError::NotFound(_) => LibError::NotFound(format!("no entry {id}")),
            e => e,
        })
    }

    /// A screen of the entry: the .scr dump (6912 bytes) when there is one,
    /// else the picture (PNG/GIF/JPEG). Shown for any entry.
    pub fn screen(&self, entry: &Entry, which: ScreenKind) -> Result<ScreenData, LibError> {
        self.fetch_screen(&entry.screens, which, &entry.id)
    }

    /// The same for a search hit.
    pub fn hit_screen(&self, hit: &Summary, which: ScreenKind) -> Result<ScreenData, LibError> {
        self.fetch_screen(&hit.screens, which, &hit.id)
    }

    fn fetch_screen(&self, screens: &[Screen], which: ScreenKind, id: &str) -> Result<ScreenData, LibError> {
        let of_kind = || screens.iter().filter(|s| s.kind == which);
        let mut paths: Vec<String> = Vec::new();
        for p in
            of_kind().filter_map(|s| s.scr_path.as_deref()).chain(of_kind().filter_map(|s| s.image_path.as_deref()))
        {
            if let Some(mp) = mirror_path(p, true)
                && !paths.contains(&mp)
            {
                paths.push(mp);
            }
        }
        let mut err = LibError::NotFound(format!(
            "no {} screen for entry {id}",
            match which {
                ScreenKind::Loading => "loading",
                ScreenKind::Running => "in-game",
            }
        ));
        for mp in paths {
            match self.fetch_file(&mp, true) {
                Ok((bytes, _, _)) => {
                    let format = ImageFormat::detect(&mp, &bytes);
                    if entry::inner_extension(&mp) == "scr" && format != ImageFormat::Scr {
                        continue;
                    }
                    return Ok(ScreenData { format, bytes, path: mp });
                }
                Err(e @ LibError::NotFound(_)) => {
                    if !matches!(err, LibError::NotFound(_)) {
                        continue;
                    }
                    err = e;
                }
                Err(e) => err = e,
            }
        }
        Err(err)
    }

    /// A mirror file: cache, else each mirror in turn. `image`: a screen
    /// or cover (counted in the capped image cache; a failure is
    /// remembered for a while so it is not asked for again and again).
    fn fetch_file(&self, mp: &str, image: bool) -> Result<(Vec<u8>, bool, String), LibError> {
        let cache_path = self.cache.file(mp).ok_or_else(|| LibError::NotFound(format!("bad path {mp}")))?;
        if let Some(b) = self.cache.read(&cache_path, None) {
            if image {
                self.cache.touch(&cache_path);
            }
            return Ok((b, true, cache_path.display().to_string()));
        }
        if !image {
            return self.fetch_from_mirrors(mp, &cache_path);
        }
        {
            let mut failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((when, e)) = failed.get(mp) {
                let ttl = if matches!(e, LibError::NotFound(_)) { FAILED_MISSING } else { FAILED_OTHER };
                if when.elapsed() < ttl {
                    return Err(e.clone());
                }
                failed.remove(mp);
            }
        }
        let r = self.fetch_from_mirrors(mp, &cache_path);
        if let Err(e) = &r {
            // Offline is not a failure of the file.
            if !matches!(e, LibError::Network(m) if m.starts_with("offline")) {
                let mut failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
                if failed.len() > 4096 {
                    failed.clear();
                }
                failed.insert(mp.to_string(), (std::time::Instant::now(), e.clone()));
            }
        }
        r
    }

    fn fetch_from_mirrors(&self, mp: &str, cache_path: &Path) -> Result<(Vec<u8>, bool, String), LibError> {
        let mut err: Option<LibError> = None;
        for url in mirror_urls(mp) {
            match self.net.get(&url, "*/*", net::FILE) {
                Ok(b) if plausible(mp, &b) => {
                    self.cache.write(cache_path, &b);
                    return Ok((b, false, url));
                }
                Ok(_) => err = Some(LibError::Parse(format!("{url}: not the expected file"))),
                // A 404 on one mirror does not hide another mirror's error.
                Err(LibError::NotFound(_)) if err.is_some() => {}
                Err(e) => err = Some(e),
            }
        }
        Err(match err {
            Some(LibError::NotFound(_)) | None => LibError::NotFound(format!("{mp} is on none of the mirrors")),
            Some(e) => e,
        })
    }

    /// Download a file of an entry (a game file or an additional download),
    /// from the cache when it is there. Refused unless the entry's files may
    /// be distributed: the rule is checked on `entry` and again on its ZXDB
    /// record (`details`), and only files of that record on the ZXDB mirrors
    /// are fetched.
    pub fn download(&self, entry: &Entry, file: &GameFile) -> Result<Download, LibError> {
        let refuse = |reason: String| LibError::NotDistributable { reason, web_page: web_page(&entry.id) };
        if let Some(reason) = entry.download_refusal() {
            return Err(refuse(reason));
        }
        let Some(mp) = mirror_path(&file.path, false) else {
            return Err(refuse(if file.path.starts_with("/denied/") {
                "Distribution of this file is denied by the copyright holder".into()
            } else {
                "This file is not hosted on the ZXDB mirrors".into()
            }));
        };
        let record = self.details(&entry.id)?;
        if let Some(reason) = record.download_refusal() {
            return Err(refuse(reason));
        }
        if !record.files.iter().chain(&record.additional).any(|f| f.path == file.path) {
            return Err(LibError::NotFound(format!("{} is not a file of entry {}", file.path, record.id)));
        }
        let (bytes, from_cache, source) = self.fetch_file(&mp, false)?;
        Ok(Download { file_name: file.file_name().to_string(), bytes, from_cache, source })
    }

    /// The file is in the cache (a `download` would not use the network,
    /// apart from refreshing a week-old record).
    pub fn is_cached(&self, file: &GameFile) -> bool {
        mirror_path(&file.path, false).and_then(|mp| self.cache.file(&mp)).is_some_and(|p| p.is_file())
    }

    /// A cover scan of the entry (front: the front inlay, else a box
    /// scan), from the cache or the mirrors. Shown for any entry.
    pub fn cover(&self, entry: &Entry, side: CoverSide) -> Result<ScreenData, LibError> {
        self.fetch_cover(&entry.covers, side, &entry.id)
    }

    /// The same for a search hit (the local catalogue's hits have covers).
    pub fn hit_cover(&self, hit: &Summary, side: CoverSide) -> Result<ScreenData, LibError> {
        self.fetch_cover(&hit.covers, side, &hit.id)
    }

    fn fetch_cover(&self, covers: &[Cover], side: CoverSide, id: &str) -> Result<ScreenData, LibError> {
        let mut candidates: Vec<&Cover> = covers.iter().filter(|c| c.side == side).collect();
        if side == CoverSide::Front {
            candidates.extend(covers.iter().filter(|c| c.side == CoverSide::Other));
        }
        let mut err = LibError::NotFound(format!("no cover for entry {id}"));
        for c in candidates {
            let Some(mp) = mirror_path(&c.path, false) else { continue };
            match self.fetch_file(&mp, true) {
                Ok((bytes, _, _)) => {
                    let format = ImageFormat::detect(&mp, &bytes);
                    if matches!(format, ImageFormat::Png | ImageFormat::Gif | ImageFormat::Jpeg) {
                        return Ok(ScreenData { format, bytes, path: mp });
                    }
                    err = LibError::Parse(format!("{mp}: not a picture"));
                }
                Err(e) => err = e,
            }
        }
        Err(err)
    }

    /// A card picture the frontend made earlier for entry `id` (`kind`:
    /// "screen" or "cover"), from the image cache.
    pub fn cached_thumbnail(&self, id: &str, kind: &str) -> Option<Vec<u8>> {
        let p = self.cache.thumb(id, kind)?;
        let b = self.cache.read(&p, None)?;
        self.cache.touch(&p);
        Some(b)
    }

    /// Keep a card picture (counted in the image cache).
    pub fn store_thumbnail(&self, id: &str, kind: &str, bytes: &[u8]) {
        if let Some(p) = self.cache.thumb(id, kind) {
            self.cache.write(&p, bytes);
        }
    }

    /// Bytes of cached screens, covers and card pictures.
    pub fn image_cache_size(&self) -> u64 {
        self.cache.image_usage()
    }

    /// Delete the cached images (downloaded games stay). Returns the bytes
    /// freed.
    pub fn clear_image_cache(&self) -> u64 {
        self.failed.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.cache.clear_images()
    }

    /// Cap of the cached images (default 256 MB); the least recently used
    /// go first when it is passed.
    pub fn set_image_cache_cap(&self, bytes: u64) {
        self.cache.set_image_cap(bytes);
    }

    /// The URLs `download` would fetch a file from, in order; empty when
    /// the file is not on the ZXDB mirrors (remote links, /denied/).
    pub fn file_urls(&self, file: &GameFile) -> Vec<String> {
        mirror_path(&file.path, false).map(|mp| mirror_urls(&mp)).unwrap_or_default()
    }

    /// See [`best_file`].
    pub fn best_file<'a>(&self, entry: &'a Entry) -> Option<&'a GameFile> {
        pick::best_file(entry)
    }

    /// See [`recommended`].
    pub fn recommended(&self, entry: &Entry) -> Settings {
        pick::recommended(entry)
    }

    /// See [`pokes`].
    pub fn pokes(&self, entry: &Entry) -> Option<GameFile> {
        pick::pokes(entry)
    }

    /// See [`instructions`].
    pub fn instructions(&self, entry: &Entry) -> Option<GameFile> {
        pick::instructions(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(normalize_id("26600").as_deref(), Some("0026600"));
        assert_eq!(normalize_id(" 0026600 ").as_deref(), Some("0026600"));
        assert_eq!(normalize_id("12345678"), None);
        assert_eq!(normalize_id("12a"), None);
        assert_eq!(normalize_id(""), None);
    }

    #[test]
    fn mirrors_for_paths() {
        assert_eq!(
            mirror_urls("/zxdb/sinclair/pokes/h/Horace Goes to the Tower (2011)(The Mojon Twins).pok"),
            [
                "https://spectrumcomputing.co.uk/zxdb/sinclair/pokes/h/Horace%20Goes%20to%20the%20Tower%20(2011)(The%20Mojon%20Twins).pok",
                "https://zxinfo.dk/media/zxdb/sinclair/pokes/h/Horace%20Goes%20to%20the%20Tower%20(2011)(The%20Mojon%20Twins).pok",
            ]
        );
        assert_eq!(mirror_urls("/pub/a.tzx.zip").len(), 3);
        assert_eq!(mirror_urls("/zxscreens/0026600/x.png"), ["https://zxinfo.dk/media/zxscreens/0026600/x.png"]);
    }

    #[test]
    fn mirror_paths() {
        assert_eq!(
            mirror_path("/pub/sinclair/games/h/H.tzx.zip", false).as_deref(),
            Some("/pub/sinclair/games/h/H.tzx.zip")
        );
        assert_eq!(mirror_path("/denied/entries/0009366/KnightLore.tzx.zip", false), None);
        assert_eq!(mirror_path("https://archive.org/download/x/KnightLore_Cargo.jpg", false), None);
        assert_eq!(mirror_path("/zxscreens/0026600/x.png", false), None);
        assert_eq!(mirror_path("/zxscreens/0026600/x.png", true).as_deref(), Some("/zxscreens/0026600/x.png"));
        assert_eq!(
            mirror_path("https://spectrumcomputing.co.uk/zxdb/a/b.pok", false).as_deref(),
            Some("/zxdb/a/b.pok")
        );
        assert_eq!(mirror_path("https://zxinfo.dk/media/pub/a.zip", false).as_deref(), Some("/pub/a.zip"));
        assert_eq!(mirror_path("https://zxinfo.dk/pub/a.zip", false), None);
        assert_eq!(mirror_path("/pub/../denied/x.zip", false), None);
        assert_eq!(mirror_path("/pub/x.zip?y", false), None);
    }

    #[test]
    fn plausibility() {
        assert!(plausible("/pub/a.tzx.zip", b"PK\x03\x04rest"));
        assert!(!plausible("/pub/a.tzx.zip", b"<html>error</html>"));
        assert!(!plausible("/pub/a.scr", b"  <!DOCTYPE html><html>"));
        assert!(plausible("/pub/a.html", b"<!DOCTYPE html><html>"));
        assert!(plausible("/pub/a.scr", &[0u8; 6912]));
        assert!(!plausible("/pub/a.pok", b""));
    }
}
