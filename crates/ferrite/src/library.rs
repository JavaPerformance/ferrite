//! The game library service: zx-library's blocking API run on worker
//! threads, so the UI and the emulation never wait for the network.
//!
//! Every job is started by a user action (a search, selecting a game,
//! Play, a download). Interactive jobs get a thread each; loading-screen
//! thumbnails for the visible cards go through one background thread that
//! steps aside while an interactive job is running.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use zx_gfx::Image;
use zx_library::Library;
pub use zx_library::{Download, Entry, FileKind, GameFile, LibError, Query, ScreenKind, SearchPage, Settings, Summary};

/// Wakes the UI when a reply is ready.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Complete local searches are cheap index views. Remote searches provide the first page.
pub enum BrowseHits {
    Catalogue(zx_library::zxdb::CatalogueMatches),
    Page(SearchPage),
}

/// What a download is for (decides what the UI does with it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Play,
    Load,
    Save,
    Pokes,
    Instructions,
}

#[allow(clippy::large_enum_variant)] // a few replies per user action
pub enum Reply {
    Search { seq: u64, query: Query, result: Result<BrowseHits, LibError> },
    More { seq: u64, page: u32, result: Result<SearchPage, LibError> },
    Details { id: String, result: Result<Arc<Entry>, LibError> },
    Screen { id: String, kind: ScreenKind, result: Result<Image, String> },
    Thumb { epoch: u64, id: String, picture: crate::config::ThumbPicture, image: Option<Image> },
    Download { id: String, file: GameFile, purpose: Purpose, result: Result<Download, LibError> },
    /// A cover scan, decoded and scaled to at most `COVER_MAX` pixels.
    Cover { id: String, side: CoverSide, result: Result<Image, String> },
    /// Local titles matched to the catalogue: (title id, ZXDB id or "");
    /// empty when there is no local catalogue.
    Matches(Vec<(String, String)>),
}

pub use zx_library::CoverSide;

/// Longest side of a decoded cover (the scans can be 2000+ pixels).
pub const COVER_MAX: usize = 1024;
/// Longest side of a cover on a result card.
pub const COVER_THUMB: usize = 256;


#[derive(Default)]
struct ThumbQueue {
    waiting: VecDeque<Summary>,
    active: Option<(u64, String)>,
    epoch: u64,
}

struct Thumbs {
    queue: Mutex<ThumbQueue>,
    cv: Condvar,
    /// Screen or cover, per `[library] thumbnail_picture`.
    picture: Mutex<crate::config::ThumbPicture>,
}

pub struct LibraryService {
    lib: Arc<Library>,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
    waker: Waker,
    thumbs: Arc<Thumbs>,
    /// Interactive jobs running (the thumbnail thread waits for 0).
    busy: Arc<AtomicUsize>,
    shutdown: Arc<AtomicBool>,
    seq: AtomicU64,
    /// The local ZXDB catalogue: its state and the running job's progress.
    catalogue: Arc<CatalogueShared>,
}

impl LibraryService {
    pub fn new(cache_dir: PathBuf, waker: Waker) -> LibraryService {
        Self::with_library(Library::new(cache_dir), waker)
    }

    pub fn with_library(lib: Library, waker: Waker) -> LibraryService {
        let (tx, rx) = mpsc::channel();
        let svc = LibraryService {
            lib: Arc::new(lib),
            tx,
            rx,
            waker,
            thumbs: Arc::new(Thumbs {
                queue: Mutex::default(),
                cv: Condvar::new(),
                picture: Mutex::new(Default::default()),
            }),
            busy: Arc::new(AtomicUsize::new(0)),
            shutdown: Arc::new(AtomicBool::new(false)),
            seq: AtomicU64::new(0),
            catalogue: Arc::new(CatalogueShared::default()),
        };
        svc.spawn_thumbnailer();
        svc
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.lib.cache_dir().to_path_buf()
    }

    pub fn set_offline(&self, offline: bool) {
        self.lib.set_offline(offline);
    }

    pub fn requests_made(&self) -> u64 {
        self.lib.requests_made()
    }

    pub fn is_cached(&self, file: &GameFile) -> bool {
        self.lib.is_cached(file)
    }

    pub fn best_file<'a>(&self, entry: &'a Entry) -> Option<&'a GameFile> {
        self.lib.best_file(entry)
    }

    pub fn recommended(&self, entry: &Entry) -> Settings {
        self.lib.recommended(entry)
    }

    pub fn pokes(&self, entry: &Entry) -> Option<GameFile> {
        self.lib.pokes(entry)
    }

    pub fn instructions(&self, entry: &Entry) -> Option<GameFile> {
        self.lib.instructions(entry)
    }

    /// Replies that have arrived.
    pub fn poll(&self) -> Vec<Reply> {
        self.rx.try_iter().collect()
    }

    /// Run `job` on its own thread; its reply wakes the UI.
    fn spawn(&self, job: impl FnOnce(&Library) -> Reply + Send + 'static) {
        let (lib, tx, waker, busy) = (self.lib.clone(), self.tx.clone(), self.waker.clone(), self.busy.clone());
        busy.fetch_add(1, Ordering::SeqCst);
        let spawned = std::thread::Builder::new().name("library".into()).spawn(move || {
            let reply = job(&lib);
            busy.fetch_sub(1, Ordering::SeqCst);
            let _ = tx.send(reply);
            waker();
        });
        if let Err(e) = spawned {
            self.busy.fetch_sub(1, Ordering::SeqCst);
            log::error!("cannot start a library thread: {e}");
        }
    }

    /// Start a fresh result set. Artwork is separately requested by the viewport.
    pub fn search(&self, query: Query, random: bool) -> u64 {
        let seq = self.invalidate_search();
        self.spawn(move |lib| {
            let result = if random {
                lib.random(&query, query.effective_page_size()).map(|hits| BrowseHits::Page(SearchPage {
                    total: hits.len() as u64,
                    page: 0,
                    page_size: hits.len() as u32,
                    hits,
                }))
            } else if let Some(matches) = lib.browse_catalogue(&query) {
                Ok(BrowseHits::Catalogue(matches))
            } else {
                lib.search_remote(&query).map(BrowseHits::Page)
            };
            Reply::Search { seq, query, result }
        });
        seq
    }

    pub fn invalidate_search(&self) -> u64 {
        self.clear_thumbnails();
        self.seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn more(&self, seq: u64, query: Query) {
        self.spawn(move |lib| Reply::More { seq, page: query.page, result: lib.search_remote(&query) });
    }

    /// Replace the pending artwork with what is now visible. A currently
    /// running fetch can finish and is never scheduled twice for this view.
    pub fn visible_thumbnails(&self, hits: Vec<Summary>) {
        let mut q = lock(&self.thumbs.queue);
        q.waiting = hits.into_iter().filter(|h| {
            (!h.screens.is_empty() || !h.covers.is_empty())
                && !q.active.as_ref().is_some_and(|(epoch, id)| *epoch == q.epoch && id == &h.id)
        }).collect();
        self.thumbs.cv.notify_all();
    }

    pub fn clear_thumbnails(&self) {
        let mut queue = lock(&self.thumbs.queue);
        queue.waiting.clear();
        queue.epoch = queue.epoch.wrapping_add(1);
    }

    pub fn thumbnail_epoch(&self) -> u64 {
        lock(&self.thumbs.queue).epoch
    }

    pub fn details(&self, id: &str) {
        let id = id.to_string();
        self.spawn(move |lib| {
            let result = lib.details(&id).map(Arc::new);
            Reply::Details { id, result }
        });
    }

    /// Match local titles (id, title, year, publisher) to the local
    /// catalogue, on a worker.
    pub fn match_titles(&self, titles: Vec<(String, String, Option<u16>, String)>) {
        self.spawn(move |lib| {
            let keys: Vec<(String, Option<u16>, String)> =
                titles.iter().map(|(_, t, y, p)| (t.clone(), *y, p.clone())).collect();
            let found = lib.match_titles(&keys).unwrap_or_default();
            Reply::Matches(
                titles.into_iter().zip(found).map(|((id, ..), z)| (id, z.unwrap_or_default())).collect(),
            )
        });
    }

    /// Both screens of an entry (each a reply).
    pub fn screens(&self, entry: Arc<Entry>) {
        for kind in [ScreenKind::Loading, ScreenKind::Running] {
            if !entry.screens.iter().any(|s| s.kind == kind) {
                continue;
            }
            let entry = entry.clone();
            self.spawn(move |lib| {
                let result =
                    lib.screen(&entry, kind).map_err(|e| e.to_string()).and_then(|d| crate::imageio::decode(&d.bytes));
                Reply::Screen { id: entry.id.clone(), kind, result }
            });
        }
    }

    pub fn download(&self, entry: Arc<Entry>, file: GameFile, purpose: Purpose) {
        self.spawn(move |lib| {
            let result = lib.download(&entry, &file);
            Reply::Download { id: entry.id.clone(), file, purpose, result }
        });
    }

    fn spawn_thumbnailer(&self) {
        let (lib, tx, waker) = (self.lib.clone(), self.tx.clone(), self.waker.clone());
        let (thumbs, busy, shutdown) = (self.thumbs.clone(), self.busy.clone(), self.shutdown.clone());
        let r = std::thread::Builder::new().name("library-thumbs".into()).spawn(move || {
            loop {
                let (hit, picture, epoch) = {
                    let mut q = lock(&thumbs.queue);
                    loop {
                        if shutdown.load(Ordering::SeqCst) {
                            return;
                        }
                        if busy.load(Ordering::SeqCst) == 0
                            && let Some(h) = q.waiting.pop_front()
                        {
                            let picture = *lock(&thumbs.picture);
                            q.active = Some((q.epoch, h.id.clone()));
                            break (h, picture, q.epoch);
                        }
                        q = thumbs
                            .cv
                            .wait_timeout(q, Duration::from_millis(100))
                            .map(|r| r.0)
                            .unwrap_or_else(|e| e.into_inner().0);
                    }
                };
                let image = card_picture(&lib, &hit, picture);
                if tx.send(Reply::Thumb { epoch, id: hit.id, picture, image }).is_err() {
                    return;
                }
                lock(&thumbs.queue).active = None;
                waker();
            }
        });
        if let Err(e) = r {
            log::error!("cannot start the thumbnail thread: {e}");
        }
    }
}

impl Drop for LibraryService {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.thumbs.cv.notify_all();
    }
}

/// A card picture for a hit: the cached one, else fetched (only for the
/// visible page), made and cached. Screens stay 256 x 192 (the card scales
/// them with crisp pixels); covers are scaled down to `COVER_THUMB`.
fn card_picture(lib: &Library, hit: &Summary, picture: crate::config::ThumbPicture) -> Option<Image> {
    use crate::config::ThumbPicture;
    let tag = match picture {
        ThumbPicture::Screen => "screen",
        ThumbPicture::Cover => "cover",
    };
    if let Some(img) = lib.cached_thumbnail(&hit.id, tag).as_deref().and_then(thumb_decode) {
        return Some(img);
    }
    let screen = || {
        lib.hit_screen(hit, ScreenKind::Loading)
            .or_else(|_| lib.hit_screen(hit, ScreenKind::Running))
            .ok()
            .and_then(|d| crate::imageio::decode(&d.bytes).ok())
            .map(|img| if img.width > 320 { shrink(&img, 256, 192) } else { img })
    };
    let img = match picture {
        ThumbPicture::Screen => screen(),
        ThumbPicture::Cover => lib
            .hit_cover(hit, CoverSide::Front)
            .ok()
            .and_then(|d| crate::imageio::decode(&d.bytes).ok())
            .map(|img| shrink(&img, COVER_THUMB, COVER_THUMB))
            .or_else(screen),
    }?;
    lib.store_thumbnail(&hit.id, tag, &thumb_encode(&img));
    Some(img)
}

/// Card pictures on disk: "FTHB", width and height (u16 LE), RGBA.
fn thumb_encode(img: &Image) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + img.data.len());
    out.extend_from_slice(b"FTHB");
    out.extend_from_slice(&(img.width as u16).to_le_bytes());
    out.extend_from_slice(&(img.height as u16).to_le_bytes());
    out.extend_from_slice(&img.data);
    out
}

fn thumb_decode(b: &[u8]) -> Option<Image> {
    if b.len() < 8 || &b[..4] != b"FTHB" {
        return None;
    }
    let (w, h) = (u16::from_le_bytes([b[4], b[5]]) as usize, u16::from_le_bytes([b[6], b[7]]) as usize);
    (w > 0 && h > 0 && b.len() == 8 + w * h * 4).then(|| Image { width: w, height: h, data: b[8..].to_vec() })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Fit `img` into `w` x `h` (area average), keeping its aspect ratio.
pub fn shrink(img: &Image, w: usize, h: usize) -> Image {
    if img.width == 0 || img.height == 0 {
        return Image { width: w, height: h, data: vec![0; w * h * 4] };
    }
    let s = (w as f32 / img.width as f32).min(h as f32 / img.height as f32).min(1.0);
    let (ow, oh) =
        (((img.width as f32 * s).round() as usize).max(1), ((img.height as f32 * s).round() as usize).max(1));
    let mut out = Image { width: ow, height: oh, data: vec![0; ow * oh * 4] };
    for y in 0..oh {
        let (y0, y1) = (y * img.height / oh, ((y + 1) * img.height / oh).max(y * img.height / oh + 1));
        for x in 0..ow {
            let (x0, x1) = (x * img.width / ow, ((x + 1) * img.width / ow).max(x * img.width / ow + 1));
            let mut acc = [0u32; 4];
            for sy in y0..y1.min(img.height) {
                for sx in x0..x1.min(img.width) {
                    let i = (sy * img.width + sx) * 4;
                    for (a, &v) in acc.iter_mut().zip(&img.data[i..i + 4]) {
                        *a += v as u32;
                    }
                }
            }
            let n = ((y1.min(img.height) - y0) * (x1.min(img.width) - x0)).max(1) as u32;
            let o = (y * ow + x) * 4;
            for (d, a) in out.data[o..o + 4].iter_mut().zip(acc) {
                *d = (a / n) as u8;
            }
        }
    }
    out
}

/// The platform cache directory for the library.
pub fn default_cache_dir() -> PathBuf {
    match crate::config::project_dirs() {
        Some(d) => d.cache_dir().join("library"),
        None => std::env::temp_dir().join("ferrite-library"),
    }
}

/// Text of an instructions file: plain text, or the first text member of
/// a zip. None for other formats (HTML, PDF, pictures...).
pub fn instructions_text(name: &str, bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(b"PK\x03\x04") {
        return unzip_text(bytes).map(|(_, t)| t);
    }
    let lower = name.to_lowercase();
    let texty = lower.ends_with(".txt") || lower.ends_with(".doc") && !bytes.starts_with(&[0xD0, 0xCF]);
    if texty || looks_like_text(bytes) { Some(decode_text(bytes)) } else { None }
}

fn looks_like_text(b: &[u8]) -> bool {
    !b.is_empty()
        && !b.starts_with(b"<") // HTML: open it in the browser instead
        && b.iter().take(4096).all(|&c| c >= 0x20 || matches!(c, b'\n' | b'\r' | b'\t' | 0x0C | 0x1A))
}

/// UTF-8, else Latin-1 (old instruction files), with Windows line ends cleaned.
fn decode_text(b: &[u8]) -> String {
    let s = match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    };
    s.replace("\r\n", "\n").replace('\r', "\n").replace('\u{1A}', "")
}

/// The first .txt member of a zip (stored or deflated).
fn unzip_text(d: &[u8]) -> Option<(String, String)> {
    let u16_at = |o: usize| d.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize);
    let u32_at = |o: usize| d.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize);
    // End of central directory.
    let eocd = (0..d.len().saturating_sub(21)).rev().find(|&i| d[i..].starts_with(b"PK\x05\x06"))?;
    let count = u16_at(eocd + 10)?;
    let mut p = u32_at(eocd + 16)?;
    let mut members = Vec::new();
    for _ in 0..count {
        if !d.get(p..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let method = u16_at(p + 10)?;
        let csize = u32_at(p + 20)?;
        let (nlen, xlen, clen) = (u16_at(p + 28)?, u16_at(p + 30)?, u16_at(p + 32)?);
        let local = u32_at(p + 42)?;
        let name = String::from_utf8_lossy(d.get(p + 46..p + 46 + nlen)?).into_owned();
        members.push((name, method, csize, local));
        p += 46 + nlen + xlen + clen;
    }
    let (name, method, csize, local) = members.into_iter().find(|(n, ..)| {
        let n = n.to_lowercase();
        n.ends_with(".txt") || n.ends_with(".doc") || n.ends_with(".nfo")
    })?;
    if !d.get(local..)?.starts_with(b"PK\x03\x04") {
        return None;
    }
    let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
    let raw = d.get(start..start + csize)?;
    let bytes = match method {
        0 => raw.to_vec(),
        8 => miniz_oxide::inflate::decompress_to_vec(raw).ok()?,
        _ => return None,
    };
    Some((name, decode_text(&bytes)))
}

/// The emulator's model for a library model id.
pub fn model(id: &str) -> Option<zx::Model> {
    zx::Model::from_id(id)
}

/// The frontend's joystick for a library joystick id.
pub fn joystick(id: &str) -> Option<crate::config::Joystick> {
    use crate::config::Joystick;
    Some(match id {
        zx_library::joystick::KEMPSTON => Joystick::Kempston,
        zx_library::joystick::SINCLAIR1 => Joystick::Sinclair1,
        zx_library::joystick::SINCLAIR2 => Joystick::Sinclair2,
        zx_library::joystick::CURSOR => Joystick::Cursor,
        zx_library::joystick::FULLER => Joystick::Fuller,
        _ => return None,
    })
}

/// Hardware a game needs that Ferrite can switch on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fix {
    KempstonMouse,
    AyOn48k,
    TurboSound,
    Specdrum,
    UlaPlus,
    Interface1,
    Printer,
    LightGun,
    BetaDisk,
    /// Load the tape from 48 BASIC entered with USR 0 (128K models).
    Usr0,
}

impl Fix {
    pub fn label(self) -> &'static str {
        match self {
            Fix::KempstonMouse => "Enable the Kempston mouse",
            Fix::AyOn48k => "Add an AY sound chip to the 48K",
            Fix::TurboSound => "Enable TurboSound (two AYs)",
            Fix::Specdrum => "Enable the Specdrum",
            Fix::UlaPlus => "Enable ULAplus",
            Fix::Interface1 => "Attach the Interface 1",
            Fix::Printer => "Attach the ZX Printer",
            Fix::LightGun => "Attach a light gun",
            Fix::BetaDisk => "Attach the Beta 128 disk interface",
            Fix::Usr0 => "Load in USR 0 mode (48 BASIC, 128K paging on)",
        }
    }
}

/// What to do about one of `Settings::needs`.
#[derive(Clone, Debug, PartialEq)]
pub enum Need {
    /// Ferrite can provide it.
    Fix(Fix),
    /// Not emulated or not something Ferrite can switch on.
    Warning(String),
}

pub fn need(name: &str, model_id: &str) -> Need {
    use zx_library::needs;
    let small = matches!(model_id, "16k" | "48k");
    match name {
        needs::KEMPSTON_MOUSE => Need::Fix(Fix::KempstonMouse),
        needs::AY if small => Need::Fix(Fix::AyOn48k),
        needs::AY => Need::Warning("AY sound (the 128K models have it)".into()),
        needs::TURBOSOUND => Need::Fix(Fix::TurboSound),
        needs::SPECDRUM => Need::Fix(Fix::Specdrum),
        needs::ULAPLUS => Need::Fix(Fix::UlaPlus),
        needs::INTERFACE1 => Need::Fix(Fix::Interface1),
        needs::PRINTER => Need::Fix(Fix::Printer),
        needs::LIGHT_GUN => Need::Fix(Fix::LightGun),
        needs::TRDOS => Need::Fix(Fix::BetaDisk),
        needs::DIVMMC => Need::Warning("DivMMC: attach it under Machine > Hardware with an SD card".into()),
        needs::USR0 if small => Need::Warning("USR 0 mode: a 128K title to load from 48 BASIC on a 128K".into()),
        needs::USR0 => Need::Fix(Fix::Usr0),
        needs::LENSLOK => Need::Warning("Lenslok copy protection: you need the decoder lens".into()),
        needs::AMX_MOUSE => Need::Warning("AMX mouse: not emulated".into()),
        needs::FULLER_BOX => Need::Warning("Fuller Box sound: not emulated (its joystick is)".into()),
        needs::MULTIFACE => Need::Warning("Multiface: not emulated".into()),
        needs::CURRAH_SPEECH => Need::Warning("Currah µSpeech: not emulated".into()),
        other => Need::Warning(format!("{other}: not emulated")),
    }
}

// ------------------------------------------------------------ catalogue

pub use zx_library::{CATALOGUE_APPROX_MB, CatalogueCheck, CatalogueInfo, Phase};

/// A catalogue job running on its thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogueJob {
    /// Opening the index in the cache (or rebuilding it from the kept dump).
    Open,
    Download,
    Check,
    Remove,
}

/// What the Library pane shows about the local catalogue.
#[derive(Clone, Debug, Default)]
pub struct CatalogueState {
    /// The cache has been looked at.
    pub opened: bool,
    /// The catalogue in use, if any.
    pub info: Option<CatalogueInfo>,
    pub job: Option<CatalogueJob>,
    /// Why the last job failed (a cancel is not an error).
    pub error: Option<LibError>,
    /// The last update check.
    pub check: Option<CatalogueCheck>,
    /// Bytes of cached images when last counted.
    pub image_bytes: u64,
}

#[derive(Default)]
struct CatalogueShared {
    state: Mutex<CatalogueState>,
    progress: zx_library::CatalogueProgress,
}

impl LibraryService {
    /// The local catalogue's state (cheap; call every frame).
    pub fn catalogue_state(&self) -> CatalogueState {
        lock(&self.catalogue.state).clone()
    }

    /// The running job's phase, bytes done and bytes in all (0: unknown).
    pub fn catalogue_progress(&self) -> (Phase, u64, u64) {
        self.catalogue.progress.get()
    }

    /// Stop the running download or build (the old catalogue stays).
    pub fn cancel_catalogue(&self) {
        self.catalogue.progress.cancel();
    }

    /// Run a catalogue job on its own thread, one at a time.
    fn catalogue_job(
        &self,
        job: CatalogueJob,
        work: impl FnOnce(&Library, &zx_library::CatalogueProgress, &mut CatalogueState) + Send + 'static,
    ) {
        {
            let mut st = lock(&self.catalogue.state);
            if st.job.is_some() {
                return;
            }
            st.job = Some(job);
            st.error = None;
            if job != CatalogueJob::Check {
                st.check = None;
            }
        }
        self.catalogue.progress.reset();
        let (lib, shared, waker) = (self.lib.clone(), self.catalogue.clone(), self.waker.clone());
        let spawned = std::thread::Builder::new().name("library-catalogue".into()).spawn(move || {
            let mut st = lock(&shared.state).clone();
            work(&lib, &shared.progress, &mut st);
            st.image_bytes = lib.image_cache_size();
            if matches!(st.error, Some(LibError::Cancelled)) {
                st.error = None;
            }
            st.opened = true;
            st.job = None;
            *lock(&shared.state) = st;
            waker();
        });
        if let Err(e) = spawned {
            log::error!("cannot start the catalogue thread: {e}");
            lock(&self.catalogue.state).job = None;
        }
    }

    /// Look at the cache: open the catalogue there, if any (no network).
    pub fn open_catalogue(&self) {
        self.catalogue_job(CatalogueJob::Open, |lib, _, st| {
            st.info = lib.catalogue_info();
            st.error = lib.catalogue_error();
        });
    }

    /// Download ZXDB from GitHub and install it. Only on the user's click.
    pub fn download_catalogue(&self) {
        self.catalogue_job(CatalogueJob::Download, |lib, p, st| match lib.download_catalogue(p) {
            Ok(info) => st.info = Some(info),
            Err(e) => st.error = Some(e),
        });
    }

    /// Ask GitHub whether a newer catalogue is published (user-clicked).
    pub fn check_catalogue(&self) {
        self.catalogue_job(CatalogueJob::Check, |lib, _, st| match lib.check_catalogue() {
            Ok(c) => st.check = Some(c),
            Err(e) => st.error = Some(e),
        });
    }

    /// Both cover scans of an entry, when it has them (each a reply).
    pub fn covers(&self, entry: Arc<Entry>) {
        for side in [CoverSide::Front, CoverSide::Back] {
            let has = entry.covers.iter().any(|c| c.side == side || (side == CoverSide::Front && c.side == CoverSide::Other));
            if !has {
                continue;
            }
            let entry = entry.clone();
            self.spawn(move |lib| {
                let result = lib
                    .cover(&entry, side)
                    .map_err(|e| e.to_string())
                    .and_then(|d| crate::imageio::decode(&d.bytes))
                    .map(|img| shrink(&img, COVER_MAX, COVER_MAX));
                Reply::Cover { id: entry.id.clone(), side, result }
            });
        }
    }

    /// Card pictures: loading screens or covers (applies to the next search).
    pub fn set_thumbnail_picture(&self, p: crate::config::ThumbPicture) {
        *lock(&self.thumbs.picture) = p;
    }

    /// Cap of the cached images, in MB.
    pub fn set_image_cache_mb(&self, mb: u32) {
        self.lib.set_image_cache_cap(mb.max(16) as u64 * 1_048_576);
    }

    /// Bytes of cached images (counted on a worker thread when the
    /// catalogue is opened; then kept up to date).
    pub fn image_cache_size(&self) -> u64 {
        lock(&self.catalogue.state).image_bytes
    }

    /// Delete the cached screens, covers and card pictures.
    pub fn clear_image_cache(&self) {
        let (lib, shared, waker) = (self.lib.clone(), self.catalogue.clone(), self.waker.clone());
        let _ = std::thread::Builder::new().name("library-clear".into()).spawn(move || {
            lib.clear_image_cache();
            lock(&shared.state).image_bytes = lib.image_cache_size();
            waker();
        });
    }

    /// Delete the downloaded dump and its index.
    pub fn remove_catalogue(&self) {
        self.catalogue_job(CatalogueJob::Remove, |lib, _, st| match lib.remove_catalogue() {
            Ok(()) => st.info = None,
            Err(e) => st.error = Some(e),
        });
    }
}

/// Human-readable size.
pub fn size_text(n: u64) -> String {
    if n < 10_000 {
        format!("{n} bytes")
    } else if n < 10_000_000 {
        format!("{} KB", n / 1024)
    } else {
        format!("{} MB", n >> 20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../zx-library/tests/fixtures");

    fn crc32(d: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in d {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }

    /// A zip with one stored member.
    fn zip(name: &str, data: &[u8]) -> Vec<u8> {
        let (crc, n, len) = (crc32(data), name.len() as u16, data.len() as u32);
        let mut z = Vec::new();
        z.extend_from_slice(b"PK\x03\x04\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00");
        z.extend_from_slice(&crc.to_le_bytes());
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(name.as_bytes());
        z.extend_from_slice(data);
        let cd = z.len() as u32;
        z.extend_from_slice(b"PK\x01\x02\x14\x00\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00");
        z.extend_from_slice(&crc.to_le_bytes());
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&[0; 12]);
        z.extend_from_slice(&0u32.to_le_bytes());
        z.extend_from_slice(name.as_bytes());
        let cd_len = z.len() as u32 - cd;
        z.extend_from_slice(b"PK\x05\x06\x00\x00\x00\x00\x01\x00\x01\x00");
        z.extend_from_slice(&cd_len.to_le_bytes());
        z.extend_from_slice(&cd.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z
    }

    fn wait(svc: &LibraryService, mut done: impl FnMut(&Reply) -> bool) -> Reply {
        let t0 = std::time::Instant::now();
        loop {
            for r in svc.poll() {
                if done(&r) {
                    return r;
                }
            }
            assert!(t0.elapsed() < Duration::from_secs(20), "no reply");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The whole Play path offline: a cache holding Horace Goes to the
    /// Tower's record, its loading screen and its tape (zipped, as on the
    /// mirrors) gives details, screens, settings and a download that the
    /// machine loads; Knight Lore is refused with its web page.
    #[test]
    fn offline_play_from_cache() {
        let Ok(record) = std::fs::read(format!("{FIXTURES}/game_0026600_horace_goes_to_the_tower.json")) else {
            eprintln!("zx-library fixtures not found; skipped");
            return;
        };
        let Ok(tape) = std::fs::read(crate::emu::tests::HORACE) else {
            eprintln!("horace.tzx not found; skipped");
            return;
        };
        let dir = std::env::temp_dir().join(format!("ferrite-lib-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("api/games")).unwrap();
        std::fs::write(dir.join("api/games/0026600.json"), &record).unwrap();
        let knight = std::fs::read(format!("{FIXTURES}/game_0009366_knight_lore.json")).unwrap();
        std::fs::write(dir.join("api/games/0009366.json"), &knight).unwrap();
        let files = dir.join("files/pub/sinclair/games/h");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("HoraceGoesToTheTower.tzx.zip"), zip("HoraceGoesToTheTower.tzx", &tape)).unwrap();
        std::fs::write(files.join("HoraceGoesToTheTower.tap.zip"), zip("HoraceGoesToTheTower.tzx", &tape)).unwrap();
        let mut scr = zx_gfx::Screen::default();
        scr.set_attr(0, 0, zx_gfx::Attr(0x3A));
        let scr_dir = dir.join("files/pub/sinclair/screens/load/h/scr");
        std::fs::create_dir_all(&scr_dir).unwrap();
        std::fs::write(scr_dir.join("HoraceGoesToTheTower.scr"), scr.to_scr()).unwrap();

        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let svc = LibraryService::new(
            dir.clone(),
            Arc::new(move || {
                w.fetch_add(1, Ordering::SeqCst);
            }),
        );
        svc.set_offline(true);
        svc.details("26600");
        let Reply::Details { result, .. } = wait(&svc, |r| matches!(r, Reply::Details { .. })) else { unreachable!() };
        let entry = result.expect("details from the cache");
        assert_eq!(entry.title, "Horace Goes to the Tower");
        assert!(woken.load(Ordering::SeqCst) >= 1);

        svc.screens(entry.clone());
        let Reply::Screen { kind, result, .. } =
            wait(&svc, |r| matches!(r, Reply::Screen { kind: ScreenKind::Loading, .. }))
        else {
            unreachable!()
        };
        assert_eq!(kind, ScreenKind::Loading);
        let img = result.expect("loading screen from the cache");
        assert_eq!((img.width, img.height), (256, 192));

        let settings = svc.recommended(&entry);
        assert_eq!(model(&settings.model), Some(zx::Model::Spectrum48k));
        let file = svc.best_file(&entry).expect("a playable file").clone();
        assert!(svc.is_cached(&file));
        svc.download(entry.clone(), file, Purpose::Play);
        let Reply::Download { purpose, result, .. } = wait(&svc, |r| matches!(r, Reply::Download { .. })) else {
            unreachable!()
        };
        assert_eq!(purpose, Purpose::Play);
        let d = result.expect("download from the cache");
        assert!(d.from_cache);
        let mut m = zx::Machine::new(zx::Model::Spectrum48k);
        let info = m.load_file(&d.file_name, &d.bytes).expect("the machine loads it");
        assert_eq!(info.kind, zx::LoadKind::Tape);
        assert_eq!(svc.requests_made(), 0, "offline: no network");

        // Refused: Knight Lore (distribution denied).
        svc.details("9366");
        let Reply::Details { result, .. } = wait(&svc, |r| matches!(r, Reply::Details { .. })) else { unreachable!() };
        let kl = result.unwrap();
        assert!(!kl.availability.is_distributable());
        if let Some(f) = kl.files.first().cloned() {
            svc.download(kl.clone(), f, Purpose::Play);
            let Reply::Download { result, .. } = wait(&svc, |r| matches!(r, Reply::Download { .. })) else {
                unreachable!()
            };
            assert!(matches!(result, Err(LibError::NotDistributable { .. })), "{result:?}");
        }
        drop(svc);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn text_and_zip() {
        assert_eq!(instructions_text("a.txt", b"Hello\r\nworld").as_deref(), Some("Hello\nworld"));
        assert_eq!(instructions_text("a.txt", b"caf\xe9").as_deref(), Some("café"));
        assert_eq!(instructions_text("a.zip", &zip("GAME.TXT", b"Keys: QAOP")).as_deref(), Some("Keys: QAOP"));
        assert_eq!(instructions_text("a.html", b"<html>"), None);
        assert_eq!(instructions_text("a.pdf", b"%PDF-1.4\x00\x01"), None);
        let img = Image { width: 256, height: 192, data: vec![200; 256 * 192 * 4] };
        let t = shrink(&img, 128, 96);
        assert_eq!((t.width, t.height), (128, 96));
        assert!(t.data.iter().all(|&v| v == 200));
    }

    #[test]
    fn mapping() {
        use crate::config::Joystick;
        assert_eq!(joystick("sinclair1"), Some(Joystick::Sinclair1));
        assert_eq!(joystick("kempston"), Some(Joystick::Kempston));
        assert_eq!(model("plus3"), Some(zx::Model::SpectrumPlus3));
        assert_eq!(model("pentagon"), Some(zx::Model::Pentagon128));
        assert_eq!(need("AY", "48k"), Need::Fix(Fix::AyOn48k));
        assert!(matches!(need("AY", "128k"), Need::Warning(_)));
        assert_eq!(need("Kempston mouse", "48k"), Need::Fix(Fix::KempstonMouse));
    }

    /// Result cards use the cached card picture: no screen or cover file,
    /// no decoding of a scan, no network.
    #[test]
    fn cards_use_the_cached_thumbnail() {
        use crate::config::ThumbPicture;
        let dir = std::env::temp_dir().join(format!("ferrite-lib-thumbs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Library::new(dir.clone());
        lib.set_offline(true);
        let hit = Summary {
            id: "0001001".into(),
            title: "Zorblax's Revenge".into(),
            year: Some(1985),
            publishers: Vec::new(),
            genre: None,
            machine_type: None,
            availability: zx_library::Availability::Available,
            score: None,
            votes: None,
            screens: vec![zx_library::Screen {
                kind: ScreenKind::Loading,
                scr_path: Some("/pub/sinclair/screens/load/z/scr/ZorblaxsRevenge.scr".into()),
                image_path: None,
            }],
            covers: vec![zx_library::Cover {
                side: CoverSide::Front,
                path: "/pub/sinclair/games-inlays/z/ZorblaxsRevenge.jpg".into(),
                format: zx_library::ImageFormat::Jpeg,
            }],
            web_page: String::new(),
        };
        // Nothing cached, offline: no picture.
        assert!(card_picture(&lib, &hit, ThumbPicture::Cover).is_none());
        // A cached card picture is used as it is.
        let img = Image { width: 3, height: 4, data: (0..48).collect() };
        lib.store_thumbnail(&hit.id, "cover", &thumb_encode(&img));
        assert_eq!(card_picture(&lib, &hit, ThumbPicture::Cover), Some(img.clone()));
        assert!(card_picture(&lib, &hit, ThumbPicture::Screen).is_none(), "per kind");
        // A screen in the cache becomes the screen card picture (256 x 192,
        // unshrunk) and is kept as one.
        let scr = dir.join("files/pub/sinclair/screens/load/z/scr/ZorblaxsRevenge.scr");
        std::fs::create_dir_all(scr.parent().unwrap()).unwrap();
        std::fs::write(&scr, [0x38u8; 6912]).unwrap();
        let shot = card_picture(&lib, &hit, ThumbPicture::Screen).unwrap();
        assert_eq!((shot.width, shot.height), (256, 192));
        std::fs::remove_file(&scr).unwrap();
        assert_eq!(card_picture(&lib, &hit, ThumbPicture::Screen), Some(shot));
        assert_eq!(lib.requests_made(), 0);
        assert!(thumb_decode(b"FTHB\x01\x00\x01\x00abc").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
