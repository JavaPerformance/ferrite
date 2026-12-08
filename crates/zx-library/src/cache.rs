//! On-disk cache.
//!
//! ```text
//! <cache_dir>/
//!   api/games/<id>.json      full records (/v3/games/<id>?mode=full), fresh for 7 days
//!   api/search/<hash>.json   search pages, fresh for 1 day (hash: FNV-1a of the URL)
//!   files/<mirror path>      downloads, screens and cover scans, e.g.
//!                            files/pub/sinclair/games/h/HoraceGoesToTheTower.tzx.zip
//!   thumbs/<id>/<kind>.thumb small pictures for result cards, made by the
//!                            frontend (so the grid never decodes full scans)
//!   zxdb/                    the local catalogue (see `zxdb`), not counted below
//! ```
//! Game files are kept for good. Images (screens, covers, thumbnails) are
//! capped (256 MB by default): reading one marks it as used, and the least
//! recently used go first when the cap is passed.
//! Stale API responses are still used when the network is unavailable.
//! Writes go to a temporary file renamed into place, so readers never see
//! half a file. Everything can be deleted at any time.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

pub(crate) const GAME_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
pub(crate) const SEARCH_TTL: Duration = Duration::from_secs(24 * 3600);

/// Default cap of the cached images.
pub const DEFAULT_IMAGE_CAP: u64 = 256 << 20;

pub(crate) struct Cache {
    root: PathBuf,
    /// Bytes of cached images (u64::MAX: not counted yet).
    image_bytes: AtomicU64,
    image_cap: AtomicU64,
}

/// Images: screens, covers, pictures and thumbnails.
pub(crate) fn is_image(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "scr" | "png" | "gif" | "jpg" | "jpeg" | "bmp" | "thumb")
}

/// Every file under `dir` (recursively) with its size and modification time.
fn walk(dir: &Path, out: &mut Vec<(SystemTime, u64, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if md.is_dir() {
            walk(&e.path(), out);
        } else if md.is_file() {
            out.push((md.modified().unwrap_or(SystemTime::UNIX_EPOCH), md.len(), e.path()));
        }
    }
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 64-bit FNV-1a.
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A path component safe on Linux, Windows and macOS.
fn safe_component(s: &str) -> Option<String> {
    if s.is_empty() || s == "." || s == ".." {
        return None;
    }
    let mut out: String = s.chars().map(|c| if c.is_control() || "<>:\"\\|?*".contains(c) { '_' } else { c }).collect();
    // Windows drops trailing dots and spaces.
    if out.ends_with('.') || out.ends_with(' ') {
        out.pop();
        out.push('_');
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        out.insert(0, '_');
    }
    Some(out)
}

impl Cache {
    pub fn new(root: PathBuf) -> Cache {
        Cache { root, image_bytes: AtomicU64::new(u64::MAX), image_cap: AtomicU64::new(DEFAULT_IMAGE_CAP) }
    }

    pub fn set_image_cap(&self, bytes: u64) {
        self.image_cap.store(bytes, Ordering::Relaxed);
        self.evict_if_needed();
    }

    /// The thumbnail of entry `id` for `kind` ("screen", "cover").
    pub fn thumb(&self, id: &str, kind: &str) -> Option<PathBuf> {
        let ok = |s: &str| !s.is_empty() && s.len() <= 16 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        (ok(id) && ok(kind)).then(|| self.root.join("thumbs").join(id).join(format!("{kind}.thumb")))
    }

    /// Every cached image: (last used, bytes, path).
    fn images(&self) -> Vec<(SystemTime, u64, PathBuf)> {
        let mut all = Vec::new();
        walk(&self.root.join("files"), &mut all);
        walk(&self.root.join("thumbs"), &mut all);
        all.retain(|(_, _, p)| is_image(p));
        all
    }

    /// Bytes of cached images (counted on first use, then kept up to date).
    pub fn image_usage(&self) -> u64 {
        let n = self.image_bytes.load(Ordering::Relaxed);
        if n != u64::MAX {
            return n;
        }
        let n = self.images().iter().map(|x| x.1).sum();
        self.image_bytes.store(n, Ordering::Relaxed);
        n
    }

    /// Mark an image as just used (least recently used go first).
    pub fn touch(&self, path: &Path) {
        if let Ok(f) = fs::File::options().write(true).open(path) {
            let _ = f.set_modified(SystemTime::now());
        }
    }

    fn evict_if_needed(&self) {
        let cap = self.image_cap.load(Ordering::Relaxed);
        if self.image_usage() > cap {
            self.evict_to(cap / 10 * 9);
        }
    }

    /// Delete the least recently used images until at most `target` bytes
    /// are left. Returns the bytes freed.
    pub fn evict_to(&self, target: u64) -> u64 {
        let mut all = self.images();
        all.sort();
        let mut total: u64 = all.iter().map(|x| x.1).sum();
        let mut freed = 0;
        for (_, len, p) in all {
            if total <= target {
                break;
            }
            if fs::remove_file(&p).is_ok() {
                total -= len;
                freed += len;
            }
        }
        self.image_bytes.store(total, Ordering::Relaxed);
        freed
    }

    /// Delete every cached image (game files stay). Returns the bytes freed.
    pub fn clear_images(&self) -> u64 {
        let freed = self.evict_to(0);
        let _ = fs::remove_dir_all(self.root.join("thumbs"));
        freed
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn game(&self, id: &str) -> PathBuf {
        self.root.join("api").join("games").join(format!("{id}.json"))
    }

    pub fn search(&self, url: &str) -> PathBuf {
        self.root.join("api").join("search").join(format!("{:016x}.json", fnv1a(url)))
    }

    /// Where a mirror path ("/pub/sinclair/...") is kept.
    pub fn file(&self, mirror_path: &str) -> Option<PathBuf> {
        let mut p = self.root.join("files");
        let mut any = false;
        for seg in mirror_path.split('/').filter(|s| !s.is_empty()) {
            p.push(safe_component(seg)?);
            any = true;
        }
        any.then_some(p)
    }

    /// The cached bytes if younger than `ttl` (None: any age).
    pub fn read(&self, path: &Path, ttl: Option<Duration>) -> Option<Vec<u8>> {
        if let Some(ttl) = ttl {
            let modified = fs::metadata(path).ok()?.modified().ok()?;
            let age = SystemTime::now().duration_since(modified).unwrap_or(Duration::ZERO);
            if age > ttl {
                return None;
            }
        }
        fs::read(path).ok()
    }

    /// Best effort: a cache that cannot be written only costs a download.
    pub fn write(&self, path: &Path, bytes: &[u8]) -> bool {
        let Some(dir) = path.parent() else { return false };
        if fs::create_dir_all(dir).is_err() {
            return false;
        }
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let tmp = dir.join(format!(".{name}.{}-{n}.tmp", std::process::id()));
        if fs::write(&tmp, bytes).is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
        let old = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
        if is_image(path) {
            let n = self.image_bytes.load(Ordering::Relaxed);
            if n != u64::MAX {
                self.image_bytes.store((n + bytes.len() as u64).saturating_sub(old), Ordering::Relaxed);
            }
            self.evict_if_needed();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_capped_least_recently_used_first() {
        let root = std::env::temp_dir().join(format!("zx-library-cache-lru-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let c = Cache::new(root.clone());
        let img = |n: u32| c.file(&format!("/pub/sinclair/screens/x/{n}.scr")).unwrap();
        let game = c.file("/pub/sinclair/games/x/Game.tzx.zip").unwrap();
        assert!(c.write(&game, &[0u8; 5000]));
        // Ten 1000-byte images, used one second apart (oldest first).
        let t0 = SystemTime::now() - Duration::from_secs(100);
        for n in 0..10 {
            assert!(c.write(&img(n), &[n as u8; 1000]));
            let f = fs::File::options().write(true).open(img(n)).unwrap();
            f.set_modified(t0 + Duration::from_secs(n as u64)).unwrap();
        }
        assert_eq!(c.image_usage(), 10_000);
        // Image 0 is read again: now the most recently used.
        c.touch(&img(0));
        // A cap of 6000: evicted down to 90 %, the oldest first.
        c.set_image_cap(6000);
        assert!(c.image_usage() <= 5400, "{}", c.image_usage());
        assert!(img(0).is_file(), "recently used survives");
        assert!(!img(1).is_file() && !img(2).is_file() && !img(3).is_file() && !img(4).is_file());
        assert!(img(9).is_file());
        assert!(game.is_file(), "game files are never evicted");
        // Writing past the cap evicts again.
        assert!(c.write(&img(10), &[1u8; 3000]));
        assert!(c.image_usage() <= 6000, "{}", c.image_usage());
        assert!(img(10).is_file());
        // A new Cache on the same directory counts what is there.
        let again = Cache::new(root.clone());
        assert_eq!(again.image_usage(), c.image_usage());
        // Thumbnails count as images; clearing keeps the games.
        let t = c.thumb("0001001", "screen").unwrap();
        assert!(c.write(&t, &[0u8; 100]));
        assert!(c.thumb("../x", "screen").is_none());
        assert!(c.clear_images() > 0);
        assert_eq!(c.image_usage(), 0);
        assert!(!t.exists() && game.is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn file_paths_are_safe() {
        let c = Cache::new(PathBuf::from("/c"));
        assert_eq!(
            c.file("/zxdb/sinclair/pokes/h/Horace Goes to the Tower (2011)(The Mojon Twins).pok").unwrap(),
            PathBuf::from("/c/files/zxdb/sinclair/pokes/h/Horace Goes to the Tower (2011)(The Mojon Twins).pok")
        );
        assert!(c.file("/pub/../../etc/passwd").is_none());
        assert!(c.file("/").is_none());
        assert_eq!(c.file("/pub/a:b?.txt").unwrap(), PathBuf::from("/c/files/pub/a_b_.txt"));
        assert_eq!(c.file("/pub/CON.txt").unwrap(), PathBuf::from("/c/files/pub/_CON.txt"));
        assert_eq!(c.file("/pub/x.").unwrap(), PathBuf::from("/c/files/pub/x_"));
    }
}
