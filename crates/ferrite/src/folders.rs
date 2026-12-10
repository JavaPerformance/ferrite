//! The Library's local folders: the user's own collection of tapes,
//! snapshots and disks (and zips of them), scanned on a worker thread,
//! grouped into titles by their TOSEC names and searched in memory.
//!
//! * **Scan**: a folder is walked recursively; every file Ferrite opens
//!   ([`EXTENSIONS`]) is a record, and every Spectrum file inside a `.zip`.
//!   Only names, sizes and modification times are read, except for zips
//!   whose member list is read once and kept.
//! * **Cache**: one JSON file per folder under Ferrite's data directory
//!   (`library/folders/`), so the next start shows the titles at once. A
//!   rescan reuses every record whose file has the same size and time;
//!   only new or changed zips are opened again.
//! * **Titles**: the files of one work are grouped (title without its
//!   version or side, year, publisher; re-releases join their original)
//!   with zx-sweep's TOSEC parser, and sorted best first with its ranking
//!   (plain dump, 48K, first side, TZX...).
//! * **Screens**: a silent background machine loads visible titles and captures
//!   a loading or program screen. Snapshots preserve their saved display.
//!   Each is kept in the Library's image cache (`thumbs/<key>/local-run-v1.thumb`,
//!   one source byte and 6912 screen bytes, or empty for a miss), keyed by the title and its
//!   files' names, sizes and times, so the grid is instant on the next
//!   start. It shares the image cache's cap, least-recently-used eviction
//!   and "Clear cached images".

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub mod preview;
use preview::Preview;
use serde::{Deserialize, Serialize};
use zx_gfx::Image;
use zx_sweep::catalog::{self, title_key};

/// The file types Ferrite opens from a folder (and inside zips).
pub const EXTENSIONS: &[&str] =
    &["tap", "tzx", "pzx", "csw", "wav", "z80", "sna", "szx", "slt", "dsk", "trd", "scl", "fdi", "udi", "mdr"];

/// Bump when the cache layout changes (old caches are rescanned).
const CACHE_VERSION: u32 = 1;

/// Zips larger than this are not opened (no Spectrum game is near it).
const MAX_ZIP: u64 = 64 << 20;

/// One file of a folder, or one member of a zip in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalFile {
    /// Relative to the folder, '/' separated.
    pub rel: String,
    /// The member of a zip ("" marks a zip without Spectrum files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// Size of the file on disk (of the zip, for a member).
    pub size: u64,
    /// Modification time, nanoseconds since 1970.
    pub mtime: u64,
    /// Uncompressed size of a zip member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpacked: Option<u64>,
}

impl LocalFile {
    /// The name the title is parsed from (the member's, for a zip).
    pub fn name(&self) -> &str {
        let n = self.member.as_deref().filter(|m| !m.is_empty()).unwrap_or(&self.rel);
        n.rsplit('/').next().unwrap_or(n)
    }

    fn is_marker(&self) -> bool {
        self.member.as_deref() == Some("")
    }
}

/// A scanned folder: what is cached on disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderIndex {
    pub version: u32,
    pub root: PathBuf,
    /// When the scan finished, seconds since 1970.
    pub scanned: u64,
    pub files: Vec<LocalFile>,
    /// Titles of this folder matched to the catalogue: title id to ZXDB
    /// id ("" when looked up and not found). Kept across rescans.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub matches: BTreeMap<String, String>,
}

/// What a rescan did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanStats {
    /// Files and zips seen.
    pub seen: usize,
    /// Records reused from the cache (same size and time).
    pub reused: usize,
    /// Files new or changed since the last scan.
    pub changed: usize,
    /// Zips opened to list their members.
    pub zips_read: usize,
    /// Records of files that are gone.
    pub removed: usize,
    pub millis: u64,
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn mtime_ns(md: &std::fs::Metadata) -> u64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)
}

fn ext_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Walk `root` and index it; records of `old` whose file kept its size and
/// time are reused (zips are not opened again). `progress` counts the
/// files seen; `cancel` stops the walk early (an error).
pub fn scan(
    root: &Path,
    old: Option<&FolderIndex>,
    progress: &AtomicUsize,
    cancel: &AtomicBool,
) -> Result<(FolderIndex, ScanStats), String> {
    let t0 = std::time::Instant::now();
    let md = std::fs::metadata(root).map_err(|e| format!("{}: {e}", root.display()))?;
    if !md.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    // The old records by file.
    let mut before: HashMap<&str, Vec<&LocalFile>> = HashMap::new();
    if let Some(old) = old.filter(|o| o.version == CACHE_VERSION) {
        for f in &old.files {
            before.entry(f.rel.as_str()).or_default().push(f);
        }
    }
    let mut stats = ScanStats::default();
    let mut files = Vec::new();
    let mut seen_rel = 0usize;
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        let mut subdirs = Vec::new();
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                subdirs.push((e.path(), rel));
                continue;
            }
            let ext = ext_of(&name);
            let zip = ext == "zip";
            if !zip && !EXTENSIONS.contains(&ext.as_str()) {
                continue;
            }
            // Follows a link to a file (not to a folder: no loops).
            let Ok(md) = std::fs::metadata(e.path()) else { continue };
            if !md.is_file() {
                continue;
            }
            seen_rel += 1;
            progress.store(seen_rel, Ordering::Relaxed);
            let (size, mtime) = (md.len(), mtime_ns(&md));
            let prev = before.remove(rel.as_str()).unwrap_or_default();
            if !prev.is_empty() && prev.iter().all(|p| p.size == size && p.mtime == mtime) {
                stats.reused += prev.len();
                files.extend(prev.into_iter().cloned());
                continue;
            }
            stats.changed += 1;
            if zip {
                stats.zips_read += 1;
                let members = if size <= MAX_ZIP {
                    std::fs::read(e.path()).ok().map(|d| zip_members(&d)).unwrap_or_default()
                } else {
                    Vec::new()
                };
                let spectrum: Vec<_> =
                    members.into_iter().filter(|(n, _)| EXTENSIONS.contains(&ext_of(n).as_str())).collect();
                if spectrum.is_empty() {
                    files.push(LocalFile { rel: rel.clone(), member: Some(String::new()), size, mtime, unpacked: None });
                }
                for (m, unpacked) in spectrum {
                    files.push(LocalFile { rel: rel.clone(), member: Some(m), size, mtime, unpacked: Some(unpacked) });
                }
            } else {
                files.push(LocalFile { rel, member: None, size, mtime, unpacked: None });
            }
        }
        // Depth first, in name order.
        subdirs.reverse();
        stack.extend(subdirs);
    }
    stats.seen = seen_rel;
    stats.removed = before.values().map(|v| v.len()).sum();
    stats.millis = t0.elapsed().as_millis() as u64;
    Ok((FolderIndex { version: CACHE_VERSION, root: root.to_path_buf(), scanned: now_secs(), files, matches: BTreeMap::new() }, stats))
}

/// Where a folder's index is cached.
pub fn cache_path(cache_dir: &Path, root: &Path) -> PathBuf {
    // FNV-1a of the path: stable across runs and platforms.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root.to_string_lossy().as_bytes() {
        h = (h ^ *b as u64).wrapping_mul(0x100_0000_01b3);
    }
    cache_dir.join(format!("{h:016x}.json"))
}

/// The default cache directory: `<data dir>/library/folders`.
pub fn default_cache_dir() -> PathBuf {
    match crate::config::project_dirs() {
        Some(d) => d.data_dir().join("library").join("folders"),
        None => std::env::temp_dir().join("ferrite-library-folders"),
    }
}

pub fn load_cache(cache_dir: &Path, root: &Path) -> Option<FolderIndex> {
    let text = std::fs::read(cache_path(cache_dir, root)).ok()?;
    let idx: FolderIndex = serde_json::from_slice(&text).ok()?;
    (idx.version == CACHE_VERSION && idx.root == root).then_some(idx)
}

pub fn save_cache(cache_dir: &Path, idx: &FolderIndex) -> Result<(), String> {
    std::fs::create_dir_all(cache_dir).map_err(|e| format!("{}: {e}", cache_dir.display()))?;
    let path = cache_path(cache_dir, &idx.root);
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec(idx).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, data).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn remove_cache(cache_dir: &Path, root: &Path) {
    let _ = std::fs::remove_file(cache_path(cache_dir, root));
}

// ---------------------------------------------------------------- titles

/// One file of a title, parsed.
#[derive(Clone, Debug)]
pub struct TitleFile {
    /// Index of the folder (in the order given to [`group`]).
    pub folder: usize,
    pub file: LocalFile,
    pub parsed: catalog::Entry,
}

impl TitleFile {
    /// The tags of the name: "48K-128K · Side A · [a]".
    pub fn tags(&self) -> String {
        let mut t: Vec<String> = self.parsed.parens.clone();
        t.extend(self.parsed.brackets.iter().map(|b| format!("[{b}]")));
        t.join(" · ")
    }

    pub fn kind(&self) -> &'static str {
        kind_of(&self.parsed.ext)
    }
}

/// What a file is, by its extension.
pub fn kind_of(ext: &str) -> &'static str {
    match ext {
        "tap" | "tzx" | "pzx" | "csw" | "wav" => "Tape",
        "z80" | "sna" | "szx" | "slt" => "Snapshot",
        "dsk" => "+3 disk",
        "trd" | "scl" | "fdi" | "udi" => "TR-DOS disk",
        "mdr" => "Microdrive",
        _ => "Other",
    }
}

/// A title: one work and its files, best first.
#[derive(Clone, Debug)]
pub struct Title {
    /// "local:" and the grouping key (stable across scans).
    pub id: String,
    pub title: String,
    /// "1987", "198x" or "".
    pub year: String,
    pub publisher: String,
    pub files: Vec<TitleFile>,
    /// The catalogue entry it was matched to (ZXDB id; "" when looked up
    /// and not found, None when not looked up yet).
    pub catalogue: Option<String>,
    /// Lower-case text searched: title, publisher, year.
    haystack: String,
}

impl Title {
    pub fn best(&self) -> &TitleFile {
        &self.files[0]
    }

    pub fn year_num(&self) -> Option<u16> {
        self.year.get(..4).and_then(|y| y.parse().ok())
    }

    /// The matched catalogue entry's id, if there is one.
    pub fn zxdb_id(&self) -> Option<&str> {
        self.catalogue.as_deref().filter(|z| !z.is_empty())
    }

    /// "TZX, Z80 · 48K, 128K".
    pub fn summary(&self) -> String {
        let mut exts: Vec<String> = Vec::new();
        let mut machines: Vec<&str> = Vec::new();
        for f in &self.files {
            let e = f.parsed.ext.to_uppercase();
            if !exts.contains(&e) {
                exts.push(e);
            }
            for p in &f.parsed.parens {
                for m in ["16K", "48K", "128K", "+2", "+3", "Pentagon"] {
                    if p.contains(m) && !machines.contains(&m) && !(m == "+2" && p.contains("+2A")) {
                        machines.push(m);
                    }
                }
            }
        }
        let n = self.files.len();
        let mut s = format!("{n} file{} · {}", if n == 1 { "" } else { "s" }, exts.join(", "));
        if !machines.is_empty() {
            s += &format!(" · {}", machines.join(", "));
        }
        s
    }
}

/// Words after " - " that name a side, part or machine, not the title
/// ("Academy - Side 2", "Renegade - 128k").
fn clean_title(t: &str) -> &str {
    let mut t = t.trim();
    while let Some((head, tail)) = t.rsplit_once(" - ") {
        let low = tail.to_ascii_lowercase();
        let w: Vec<&str> = low.split_whitespace().collect();
        let side = matches!(w.first(), Some(&("side" | "part" | "tape" | "disk" | "disc" | "cassette")))
            && w.len() <= 4;
        let machine = matches!(w.as_slice(), [m] if ["16k", "48k", "128k", "+2", "+3", "48", "128"].contains(m));
        if side || machine {
            t = head.trim();
        } else {
            break;
        }
    }
    t
}

fn year_key(y: &str) -> String {
    y.chars().take(4).collect()
}

/// A year key with no year in it: "19xx", "198x" or none.
fn unknown_year(y: &str) -> bool {
    !y.bytes().all(|b| b.is_ascii_digit()) || y.is_empty()
}

/// The title after a series' name and number: "dizzy 6 - dizzy, prince
/// of the yolkfolk" -> "dizzy, prince of the yolkfolk".
fn after_series(key: &str) -> Option<&str> {
    let (head, rest) = key.split_once(" - ")?;
    let (name, n) = head.trim().rsplit_once(' ')?;
    let rest = rest.trim();
    (!name.trim().is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && !rest.is_empty()).then_some(rest)
}

/// Parse a file's name: TOSEC, or the zip's name for a member without one.
pub fn parse_file(f: &LocalFile) -> catalog::Entry {
    let mut e = catalog::parse("", f.name(), f.unpacked.unwrap_or(f.size));
    if let Some(m) = f.member.as_deref().filter(|m| !m.is_empty()) {
        let zip_name = f.rel.rsplit('/').next().unwrap_or(&f.rel);
        let z = catalog::parse("", zip_name, f.size);
        if e.year.is_empty() && !z.year.is_empty() {
            let (parens, brackets) = (std::mem::take(&mut e.parens), std::mem::take(&mut e.brackets));
            let member_title = e.title.clone();
            e.title = z.title;
            e.year = z.year;
            e.publisher = z.publisher;
            e.parens = z.parens;
            e.brackets = z.brackets;
            // "Side B" and the like from a member named "game - side b.tap".
            if clean_title(&member_title) != member_title
                && let Some((_, tail)) = member_title.rsplit_once(" - ")
            {
                e.parens.push(tail.to_string());
            }
            e.parens.extend(parens);
            e.brackets.extend(brackets);
        }
        let _ = m;
    } else if clean_title(&e.title) != e.title
        && let Some((_, tail)) = e.title.rsplit_once(" - ")
    {
        // A plain name ("Academy - Side 2.tzx"): the side is a tag.
        e.parens.push(tail.to_string());
    }
    e.title = clean_title(&e.title).to_string();
    e
}

/// Group the files of `folders` into titles, sorted by title.
pub fn group(folders: &[&FolderIndex]) -> Vec<Title> {
    // title key -> the works by (year, publisher), and the re-releases.
    type Works = BTreeMap<(String, String), Vec<TitleFile>>;
    let mut by_title: BTreeMap<String, (Works, Vec<TitleFile>)> = BTreeMap::new();
    for (fi, idx) in folders.iter().enumerate() {
        for f in &idx.files {
            if f.is_marker() {
                continue;
            }
            let parsed = parse_file(f);
            let key = title_key(&parsed.title).to_lowercase();
            let tf = TitleFile { folder: fi, file: f.clone(), parsed };
            let slot = by_title.entry(key).or_default();
            if tf.parsed.rerelease() {
                slot.1.push(tf);
            } else {
                slot.0.entry((year_key(&tf.parsed.year), tf.parsed.publisher.to_lowercase())).or_default().push(tf);
            }
        }
    }
    // A title named after its series ("Dizzy 6 - Dizzy, Prince of the
    // YolkFolk") takes the works of the bare name ("Dizzy, Prince Of The
    // Yolkfolk (19xx)") whose publisher matches or whose year is unknown.
    let series: Vec<(String, String)> = by_title
        .keys()
        .filter_map(|k| after_series(k).filter(|r| by_title.contains_key(*r)).map(|r| (k.clone(), r.to_string())))
        .collect();
    for (k, r) in series {
        if !by_title.contains_key(&k) {
            continue;
        }
        let Some((works, rereleases)) = by_title.remove(&r) else { continue };
        let mut kept = Works::new();
        if let Some(long) = by_title.get_mut(&k) {
            for ((year, publisher), files) in works {
                let to = long.0.keys().find(|(_, p)| !p.is_empty() && *p == publisher).cloned();
                let to = to.or_else(|| unknown_year(&year).then(|| long.0.keys().next().cloned()).flatten());
                match to.and_then(|to| long.0.get_mut(&to)) {
                    Some(work) => work.extend(files),
                    None => {
                        kept.insert((year, publisher), files);
                    }
                }
            }
            if kept.is_empty() {
                long.1.extend(rereleases);
                continue;
            }
        }
        by_title.insert(r, (kept, rereleases));
    }
    let mut titles = Vec::new();
    for (key, (mut works, rereleases)) in by_title {
        for e in rereleases {
            let y = year_key(&e.parsed.year);
            let same_year: Vec<(String, String)> = works.keys().filter(|(wy, _)| *wy == y).cloned().collect();
            let k = if same_year.len() == 1 {
                same_year[0].clone()
            } else if works.len() == 1 && works.keys().next().is_some_and(|(wy, _)| *wy <= y) {
                works.keys().next().cloned().unwrap_or_default()
            } else {
                (y, e.parsed.publisher.to_lowercase())
            };
            works.entry(k).or_default().push(e);
        }
        for ((year, publisher_key), mut files) in works {
            files.sort_by_key(|f| (f.parsed.rank(), f.folder));
            let best = &files[0].parsed;
            let title = title_key(&best.title);
            let publisher = files.iter().find(|f| !f.parsed.rerelease()).map_or(&best.publisher, |f| &f.parsed.publisher);
            let haystack = format!("{} {} {}", title, publisher, year).to_lowercase();
            let id = format!("local:{key}|{year}|{publisher_key}");
            let catalogue = files.iter().find_map(|f| folders.get(f.folder).and_then(|i| i.matches.get(&id)).cloned());
            titles.push(Title { id, title, year, publisher: publisher.clone(), files, catalogue, haystack });
        }
    }
    titles.sort_by(|a, b| {
        let (x, y) = (a.title.to_lowercase(), b.title.to_lowercase());
        x.cmp(&y).then_with(|| a.year.cmp(&b.year)).then_with(|| a.id.cmp(&b.id))
    });
    titles
}

/// Titles matching every word of `text` (in the title, publisher or
/// year): those whose title starts with the text first, then title
/// order; every title for an empty text.
pub fn search(titles: &[Title], text: &str) -> Vec<usize> {
    let words: Vec<String> = text.split_whitespace().map(|w| w.to_lowercase()).collect();
    let whole = words.join(" ");
    let mut hits: Vec<usize> = titles
        .iter()
        .enumerate()
        .filter(|(_, t)| words.iter().all(|w| t.haystack.contains(w.as_str())))
        .map(|(i, _)| i)
        .collect();
    if !whole.is_empty() {
        hits.sort_by_key(|&i| !titles[i].haystack.starts_with(&whole));
    }
    hits
}

/// The number of titles each folder has (a title in two folders counts
/// in both).
pub fn titles_per_folder(titles: &[Title], folders: usize) -> Vec<usize> {
    let mut n = vec![0; folders];
    for t in titles {
        let mut seen = vec![false; folders];
        for f in &t.files {
            if f.folder < folders && !seen[f.folder] {
                seen[f.folder] = true;
                n[f.folder] += 1;
            }
        }
    }
    n
}

// ---------------------------------------------------------------- files

/// Read a file of a folder (a zip's member unpacked): its name and bytes.
pub fn read_file(root: &Path, f: &LocalFile) -> Result<(String, Vec<u8>), String> {
    let path = root.join(&f.rel);
    let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    match f.member.as_deref() {
        Some(m) if !m.is_empty() => {
            let bytes = zip_member(&data, m).ok_or_else(|| format!("{}: cannot unpack {m}", path.display()))?;
            Ok((m.rsplit('/').next().unwrap_or(m).to_string(), bytes))
        }
        _ => Ok((f.name().to_string(), data)),
    }
}

struct ZipEntry {
    name: String,
    method: usize,
    csize: usize,
    usize_: usize,
    local: usize,
}

fn zip_entries(d: &[u8]) -> Vec<ZipEntry> {
    let u16_at = |o: usize| d.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize);
    let u32_at = |o: usize| d.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let mut out = Vec::new();
    if !d.starts_with(b"PK\x03\x04") {
        return out;
    }
    let min = d.len().saturating_sub(22 + 65_535);
    let Some(eocd) = (min..d.len().saturating_sub(21)).rev().find(|&i| d[i..].starts_with(b"PK\x05\x06")) else {
        return out;
    };
    let (Some(count), Some(mut p)) = (u16_at(eocd + 10), u32_at(eocd + 16)) else { return out };
    for _ in 0..count {
        if !d.get(p..).is_some_and(|s| s.starts_with(b"PK\x01\x02")) {
            break;
        }
        let (Some(method), Some(csize), Some(usize_), Some(nlen), Some(xlen), Some(clen), Some(local)) = (
            u16_at(p + 10),
            u32_at(p + 20),
            u32_at(p + 24),
            u16_at(p + 28),
            u16_at(p + 30),
            u16_at(p + 32),
            u32_at(p + 42),
        ) else {
            break;
        };
        let Some(name) = d.get(p + 46..p + 46 + nlen) else { break };
        let name = String::from_utf8_lossy(name).into_owned();
        if !name.ends_with('/') {
            out.push(ZipEntry { name, method, csize, usize_, local });
        }
        p += 46 + nlen + xlen + clen;
    }
    out
}

/// The members of a zip and their unpacked sizes.
pub fn zip_members(d: &[u8]) -> Vec<(String, u64)> {
    zip_entries(d).into_iter().map(|e| (e.name, e.usize_ as u64)).collect()
}

/// One member of a zip, unpacked (stored or deflated).
pub fn zip_member(d: &[u8], member: &str) -> Option<Vec<u8>> {
    let e = zip_entries(d).into_iter().find(|e| e.name == member)?;
    let u16_at = |o: usize| d.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize);
    if !d.get(e.local..)?.starts_with(b"PK\x03\x04") {
        return None;
    }
    let start = e.local + 30 + u16_at(e.local + 26)? + u16_at(e.local + 28)?;
    let raw = d.get(start..start + e.csize)?;
    match e.method {
        0 => Some(raw.to_vec()),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, 64 << 20).ok().filter(|v| v.len() == e.usize_),
        _ => None,
    }
}

// ---------------------------------------------------------------- screens

/// The loading screen of a tape or the screen of a snapshot (6912 bytes),
/// where that is cheap; None for disks and anything unusual.
pub fn screen_of(name: &str, data: &[u8]) -> Option<Vec<u8>> {
    match ext_of(name).as_str() {
        "tap" | "tzx" | "pzx" | "csw" => {
            if matches!(ext_of(name).as_str(), "csw") {
                return None;
            }
            let tape = zx_tape::Tape::from_bytes(data, name).ok()?;
            (0..tape.blocks().len()).find_map(|i| {
                let d = tape.block_data(i)?;
                // Flag, 6912 bytes, checksum.
                (d.len() == 6914 && d[0] == 0xFF).then(|| d[1..6913].to_vec())
            })
        }
        "sna" if data.len() >= 27 + 6912 => Some(data[27..27 + 6912].to_vec()),
        "z80" | "slt" => z80_screen(data),
        "szx" => szx_screen(data),
        _ => None,
    }
}

/// Undo the .z80 run-length coding (ED ED n b) of `src` into at most `max` bytes.
fn z80_unpack(src: &[u8], max: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(max);
    let mut i = 0;
    while i < src.len() && out.len() < max {
        if i + 3 < src.len() && src[i] == 0xED && src[i + 1] == 0xED {
            let (n, b) = (src[i + 2] as usize, src[i + 3]);
            out.extend(std::iter::repeat_n(b, n));
            i += 4;
        } else {
            out.push(src[i]);
            i += 1;
        }
    }
    out.truncate(max);
    out
}

fn z80_screen(d: &[u8]) -> Option<Vec<u8>> {
    if d.len() < 30 {
        return None;
    }
    let pc = u16::from_le_bytes([d[6], d[7]]);
    if pc != 0 {
        // Version 1: 48K of RAM from 0x4000, maybe compressed.
        let flags = if d[12] == 0xFF { 1 } else { d[12] };
        let body = &d[30..];
        let ram = if flags & 0x20 != 0 { z80_unpack(body, 0xC000) } else { body.to_vec() };
        return (ram.len() >= 6912).then(|| ram[..6912].to_vec());
    }
    let extra = u16::from_le_bytes([*d.get(30)?, *d.get(31)?]) as usize;
    let mut p = 32 + extra;
    // Page 8: 0x4000 in 48K mode, RAM page 5 on the 128K models.
    while p + 3 <= d.len() {
        let len = u16::from_le_bytes([d[p], d[p + 1]]) as usize;
        let page = d[p + 2];
        let (data_len, packed) = if len == 0xFFFF { (16384, false) } else { (len, true) };
        let body = d.get(p + 3..(p + 3 + data_len).min(d.len()))?;
        if page == 8 {
            let ram = if packed { z80_unpack(body, 16384) } else { body.to_vec() };
            return (ram.len() >= 6912).then(|| ram[..6912].to_vec());
        }
        p += 3 + data_len;
    }
    None
}

fn szx_screen(d: &[u8]) -> Option<Vec<u8>> {
    if !d.starts_with(b"ZXST") {
        return None;
    }
    let mut p = 8;
    while p + 8 <= d.len() {
        let id = &d[p..p + 4];
        let size = u32::from_le_bytes([d[p + 4], d[p + 5], d[p + 6], d[p + 7]]) as usize;
        let body = d.get(p + 8..p + 8 + size)?;
        if id == b"RAMP" && body.len() >= 3 && body[2] == 5 {
            let flags = u16::from_le_bytes([body[0], body[1]]);
            let ram = if flags & 1 != 0 {
                miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&body[3..], 16384).ok()?
            } else {
                body[3..].to_vec()
            };
            return (ram.len() >= 6912).then(|| ram[..6912].to_vec());
        }
        p += 8 + size;
    }
    None
}

// ---------------------------------------------------------------- service

/// A reply from the folder workers.
pub enum LocalReply {
    /// The titles of every folder known so far, and the folders (in the
    /// order of `TitleFile::folder`).
    Titles { titles: Arc<Vec<Title>>, folders: Vec<FolderInfo> },
    /// A scan finished.
    Scanned { root: PathBuf, stats: ScanStats },
    /// A scan failed (the folder is gone, unreadable...).
    Failed { root: PathBuf, error: String },
    /// A title's screen, full size (None: no cheap screen).
    Screen { id: String, key: u64, image: Option<(preview::Source, Image)> },
}

/// A folder as the pane shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderInfo {
    pub root: PathBuf,
    /// When it was last scanned (seconds since 1970).
    pub scanned: u64,
    pub files: usize,
    pub titles: usize,
}

enum Job {
    /// The folders, in the pane's order (others are forgotten).
    Folders(Vec<PathBuf>),
    /// Catalogue matches of titles (title id, ZXDB id or ""), kept in the
    /// indexes of the folders that hold the titles' files.
    Matches(Vec<(String, String)>),
    /// Show the cache, then rescan (always, or only without a cache).
    Scan { root: PathBuf, always: bool },
}

/// One screen to read: the title's id, its folder and file.
pub struct ScreenJob {
    pub id: String,
    /// Files to try in turn (folder, file): the first screen found wins.
    pub files: Vec<(PathBuf, LocalFile)>,
}

/// How many of a title's files are tried for its screen.
pub const SCREEN_TRIES: usize = 4;

/// Where a title's screen is kept in the image cache rooted at `cache`:
/// `thumbs/<key>/local-run-v1.thumb`, the key a hash of the title and its files
/// (a changed file reads the screen again).
pub fn screen_cache_path(cache: &Path, job: &ScreenJob) -> PathBuf {
    cache.join("thumbs").join(format!("{:016x}", screen_key(job))).join("local-run-v1.thumb")
}

pub fn screen_key(job: &ScreenJob) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: &[u8]| {
        for &x in b.iter().chain(&[0u8]) {
            h = (h ^ x as u64).wrapping_mul(0x100_0000_01b3);
        }
    };
    eat(job.id.as_bytes());
    for (root, f) in &job.files {
        eat(root.to_string_lossy().as_bytes());
        eat(f.rel.as_bytes());
        eat(f.member.as_deref().unwrap_or("").as_bytes());
        eat(&f.size.to_le_bytes());
        eat(&f.mtime.to_le_bytes());
    }
    h
}

/// A title's cached screen: Some(None) when it is known to have none.
fn cached_screen(cache: &Path, job: &ScreenJob) -> Option<Option<Preview>> {
    let p = screen_cache_path(cache, job);
    let b = std::fs::read(&p).ok()?;
    // Just used: the least recently used go first.
    if let Ok(f) = std::fs::File::options().write(true).open(&p) {
        let _ = f.set_modified(SystemTime::now());
    }
    match b.len() {
        0 => Some(None),
        6913 => Preview::decode(&b).map(Some),
        _ => None,
    }
}

/// Keep a title's screen (or that it has none) in the image cache.
fn store_screen(cache: &Path, job: &ScreenJob, preview: Option<&Preview>) {
    let p = screen_cache_path(cache, job);
    let Some(dir) = p.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = p.with_extension("thumb.tmp");
    let mut bytes = Vec::new();
    if let Some(p) = preview {
        bytes.push(p.source as u8);
        bytes.extend_from_slice(&p.screen);
    }
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, &p).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The files of a title to look for a screen in: the best one, then other
/// tapes, then snapshots (a game's screen when the tapes have none).
pub fn screen_candidates(t: &Title) -> Vec<&TitleFile> {
    let cheap = |f: &&TitleFile| matches!(f.parsed.ext.as_str(), "tap" | "tzx" | "pzx" | "z80" | "sna" | "szx" | "slt");
    let mut out: Vec<&TitleFile> = vec![t.best()];
    let tapes = t.files.iter().skip(1).filter(cheap).filter(|f| kind_of(&f.parsed.ext) == "Tape");
    let snaps = t.files.iter().skip(1).filter(cheap).filter(|f| kind_of(&f.parsed.ext) == "Snapshot");
    for f in tapes.take(2).chain(snaps.take(2)) {
        if out.len() < SCREEN_TRIES {
            out.push(f);
        }
    }
    out
}

struct Queue<T> {
    items: Mutex<VecDeque<T>>,
    cv: Condvar,
}

impl<T> Queue<T> {
    fn new() -> Arc<Queue<T>> {
        Arc::new(Queue { items: Mutex::new(VecDeque::new()), cv: Condvar::new() })
    }

    /// The next item, or None at shutdown.
    fn next(&self, shutdown: &AtomicBool) -> Option<T> {
        let mut q = lock(&self.items);
        loop {
            if shutdown.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(j) = q.pop_front() {
                return Some(j);
            }
            q = self.cv.wait_timeout(q, Duration::from_millis(200)).map(|r| r.0).unwrap_or_else(|e| e.into_inner().0);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The folder being scanned and its count of files seen.
type Scanning = Option<(PathBuf, Arc<AtomicUsize>)>;

/// The folder workers: one thread scans (folder after folder), one reads
/// screens. Neither ever blocks the UI or the emulation.
pub struct FolderService {
    cache_dir: PathBuf,
    jobs: Arc<Queue<Job>>,
    screens: Arc<Queue<ScreenJob>>,
    wanted_screens: Arc<Mutex<std::collections::HashSet<String>>>,
    rx: Receiver<LocalReply>,
    /// The folder being scanned and the files seen so far.
    scanning: Arc<Mutex<Scanning>>,
    /// Scans waiting or running.
    pending: Arc<AtomicUsize>,
    shutdown: Arc<AtomicBool>,
    /// The image cache the screens are kept in (None: not kept).
    screen_cache: Arc<Mutex<Option<PathBuf>>>,
}

impl FolderService {
    pub fn new(cache_dir: PathBuf, waker: crate::library::Waker) -> FolderService {
        let (tx, rx) = mpsc::channel();
        let svc = FolderService {
            cache_dir,
            jobs: Queue::new(),
            screens: Queue::new(),
            wanted_screens: Default::default(),
            rx,
            scanning: Arc::new(Mutex::new(None)),
            pending: Arc::new(AtomicUsize::new(0)),
            shutdown: Arc::new(AtomicBool::new(false)),
            screen_cache: Arc::new(Mutex::new(None)),
        };
        svc.spawn_scanner(tx.clone(), waker.clone());
        svc.spawn_screens(tx, waker);
        svc
    }

    /// Show `root` from its cache at once, then scan it: always, or only
    /// when it has no cache (`always` false: the start of a session).
    pub fn scan(&self, root: PathBuf, always: bool) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        lock(&self.jobs.items).push_back(Job::Scan { root, always });
        self.jobs.cv.notify_all();
    }

    pub fn busy(&self) -> bool {
        self.pending.load(Ordering::SeqCst) > 0
    }

    /// The folder being scanned and the files seen so far.
    pub fn progress(&self) -> Option<(PathBuf, usize)> {
        lock(&self.scanning).as_ref().map(|(p, n)| (p.clone(), n.load(Ordering::Relaxed)))
    }

    /// Read these screens (replacing any not read yet); `first` goes
    /// before them (the selected title).
    pub fn screens(&self, jobs: Vec<ScreenJob>, first: Option<ScreenJob>) {
        let mut q = lock(&self.screens.items);
        q.clear();
        q.extend(first);
        q.extend(jobs);
        *lock(&self.wanted_screens) = q.iter().map(|job| job.id.clone()).collect();
        self.screens.cv.notify_all();
    }

    /// Keep the screens in this image cache (the Library's cache root).
    pub fn set_screen_cache(&self, dir: PathBuf) {
        *lock(&self.screen_cache) = Some(dir);
    }

    /// Read one screen before the others.
    pub fn screen_first(&self, job: ScreenJob) {
        let mut q = lock(&self.screens.items);
        lock(&self.wanted_screens).insert(job.id.clone());
        q.push_front(job);
        self.screens.cv.notify_all();
    }

    /// The folders the pane has, in order (a removed one is forgotten,
    /// its cache deleted).
    pub fn set_folders(&self, roots: Vec<PathBuf>) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        lock(&self.jobs.items).push_back(Job::Folders(roots));
        self.jobs.cv.notify_all();
    }

    /// Keep catalogue matches (title id, ZXDB id or "") in the folder
    /// indexes; the titles are sent again with them.
    pub fn store_matches(&self, matches: Vec<(String, String)>) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        lock(&self.jobs.items).push_back(Job::Matches(matches));
        self.jobs.cv.notify_all();
    }

    pub fn forget(&self, root: &Path) {
        remove_cache(&self.cache_dir, root);
    }

    pub fn poll(&self) -> Vec<LocalReply> {
        self.rx.try_iter().collect()
    }

    fn spawn_scanner(&self, tx: Sender<LocalReply>, waker: crate::library::Waker) {
        let (jobs, scanning, pending, shutdown) =
            (self.jobs.clone(), self.scanning.clone(), self.pending.clone(), self.shutdown.clone());
        let cache_dir = self.cache_dir.clone();
        let r = std::thread::Builder::new().name("library-folders".into()).spawn(move || {
            let mut order: Vec<PathBuf> = Vec::new();
            let mut known: HashMap<PathBuf, Arc<FolderIndex>> = HashMap::new();
            // Group every known folder and send the titles.
            let publish = |order: &[PathBuf], known: &HashMap<PathBuf, Arc<FolderIndex>>| {
                let present: Vec<&FolderIndex> = order.iter().filter_map(|r| known.get(r).map(|i| &**i)).collect();
                let titles = group(&present);
                let per = titles_per_folder(&titles, present.len());
                let folders = present
                    .iter()
                    .zip(per)
                    .map(|(i, n)| FolderInfo {
                        root: i.root.clone(),
                        scanned: i.scanned,
                        files: i.files.iter().filter(|f| !f.is_marker()).count(),
                        titles: n,
                    })
                    .collect();
                let _ = tx.send(LocalReply::Titles { titles: Arc::new(titles), folders });
                waker();
            };
            while let Some(job) = jobs.next(&shutdown) {
                let send = |r: LocalReply| {
                    let _ = tx.send(r);
                    waker();
                };
                let (root, always) = match job {
                    Job::Folders(roots) => {
                        known.retain(|r, _| roots.contains(r));
                        order = roots;
                        publish(&order, &known);
                        pending.fetch_sub(1, Ordering::SeqCst);
                        waker();
                        continue;
                    }
                    Job::Matches(matches) => {
                        let present: Vec<PathBuf> = order.iter().filter(|r| known.contains_key(*r)).cloned().collect();
                        let titles = {
                            let idx: Vec<&FolderIndex> = present.iter().filter_map(|r| known.get(r).map(|i| &**i)).collect();
                            group(&idx)
                        };
                        let by_id: HashMap<&str, &Title> = titles.iter().map(|t| (t.id.as_str(), t)).collect();
                        let mut changed: HashMap<usize, FolderIndex> = HashMap::new();
                        for (tid, zid) in &matches {
                            let Some(t) = by_id.get(tid.as_str()) else { continue };
                            for f in &t.files {
                                let Some(root) = present.get(f.folder) else { continue };
                                let idx = changed.entry(f.folder).or_insert_with(|| (*known[root]).clone());
                                idx.matches.insert(tid.clone(), zid.clone());
                            }
                        }
                        for (fi, idx) in changed {
                            if let Err(e) = save_cache(&cache_dir, &idx) {
                                log::warn!("library folders: cannot keep the matches of {}: {e}", idx.root.display());
                            }
                            known.insert(present[fi].clone(), Arc::new(idx));
                        }
                        publish(&order, &known);
                        pending.fetch_sub(1, Ordering::SeqCst);
                        waker();
                        continue;
                    }
                    Job::Scan { root, always } => (root, always),
                };
                if !order.contains(&root) {
                    order.push(root.clone());
                }
                let cached = known.get(&root).cloned().or_else(|| load_cache(&cache_dir, &root).map(Arc::new));
                if let Some(c) = &cached
                    && !known.contains_key(&root)
                {
                    known.insert(root.clone(), c.clone());
                    publish(&order, &known);
                }
                if always || cached.is_none() {
                    let seen = Arc::new(AtomicUsize::new(0));
                    *lock(&scanning) = Some((root.clone(), seen.clone()));
                    match scan(&root, cached.as_deref(), &seen, &shutdown) {
                        Ok((mut index, stats)) => {
                            // The catalogue matches stay (titles ids are stable).
                            if let Some(c) = &cached {
                                index.matches = c.matches.clone();
                            }
                            if let Err(e) = save_cache(&cache_dir, &index) {
                                log::warn!("library folders: cannot cache {}: {e}", root.display());
                            }
                            log::info!(
                                "library folders: {} scanned: {} files, {} reused, {} new or changed, {} zips read, {} gone, {} ms",
                                root.display(),
                                stats.seen,
                                stats.reused,
                                stats.changed,
                                stats.zips_read,
                                stats.removed,
                                stats.millis
                            );
                            // Removed while it was scanned: dropped.
                            if order.contains(&root) {
                                known.insert(root.clone(), Arc::new(index));
                                publish(&order, &known);
                            }
                            send(LocalReply::Scanned { root: root.clone(), stats });
                        }
                        Err(error) => send(LocalReply::Failed { root: root.clone(), error }),
                    }
                    *lock(&scanning) = None;
                }
                pending.fetch_sub(1, Ordering::SeqCst);
                waker();
            }
        });
        if let Err(e) = r {
            log::error!("cannot start the library folder thread: {e}");
        }
    }

    fn spawn_screens(&self, tx: Sender<LocalReply>, waker: crate::library::Waker) {
        let (queue, shutdown, cache) = (self.screens.clone(), self.shutdown.clone(), self.screen_cache.clone());
        let wanted = self.wanted_screens.clone();
        let r = std::thread::Builder::new().name("library-screens".into()).spawn(move || {
            while let Some(job) = queue.next(&shutdown) {
                let cache = lock(&cache).clone();
                let cancelled = || shutdown.load(Ordering::Relaxed) || !lock(&wanted).contains(&job.id);
                let scr = match cache.as_deref().and_then(|c| cached_screen(c, &job)) {
                    Some(known) => known,
                    None => {
                        let scr = job.files.iter().find_map(|(root, file)| {
                            if cancelled() { return None; }
                            let (name, data) = read_file(root, file).ok()?;
                            preview::capture(&name, &data, cancelled)
                        });
                        if cancelled() { continue; }
                        if let Some(c) = &cache {
                            store_screen(c, &job, scr.as_ref());
                        }
                        scr
                    }
                };
                let image = scr.and_then(|p| crate::imageio::decode_scr(&p.screen).map(|img| (p.source, img)));
                if tx.send(LocalReply::Screen { key: screen_key(&job), id: job.id, image }).is_err() {
                    return;
                }
                waker();
            }
        });
        if let Err(e) = r {
            log::error!("cannot start the library screen thread: {e}");
        }
    }
}

impl Drop for FolderService {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.jobs.cv.notify_all();
        self.screens.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lf(rel: &str) -> LocalFile {
        LocalFile { rel: rel.into(), member: None, size: 1000, mtime: 1, unpacked: None }
    }

    fn idx(names: &[&str]) -> FolderIndex {
        FolderIndex {
            version: CACHE_VERSION,
            root: "/x".into(),
            scanned: 0,
            files: names.iter().map(|n| lf(n)).collect(),
            matches: BTreeMap::new(),
        }
    }

    fn titles(names: &[&str]) -> Vec<Title> {
        group(&[&idx(names)])
    }

    #[test]
    fn tosec_names() {
        let e = parse_file(&lf("O/Out Run (1987)(U.S. Gold)(48K-128K)(Side A)[a][SpeedLock 4].tzx"));
        assert_eq!((e.title.as_str(), e.year.as_str(), e.publisher.as_str()), ("Out Run", "1987", "U.S. Gold"));
        assert_eq!(e.parens, ["48K-128K", "Side A"]);
        assert_eq!(e.brackets, ["a", "SpeedLock 4"]);
        // Plain names: the side and the machine are tags, not the title.
        let e = parse_file(&lf("Academy - Side 2.tzx"));
        assert_eq!(e.title, "Academy");
        assert_eq!(e.parens, ["Side 2"]);
        assert_eq!(parse_file(&lf("Renegade - 128k.tap")).title, "Renegade");
        assert_eq!(parse_file(&lf("Kung-Fu - The Way of the Exploding Fist.tap")).title,
            "Kung-Fu - The Way of the Exploding Fist");
        // Brackets without a year, an unknown year, a title with parentheses after it.
        let e = parse_file(&lf("Manic Miner [a].tap"));
        assert_eq!((e.title.as_str(), e.brackets.as_slice()), ("Manic Miner", &["a".to_string()][..]));
        assert_eq!(parse_file(&lf("Elite (198x)(Firebird).tzx")).year, "198x");
        // A member without a TOSEC name takes the zip's.
        let z = LocalFile {
            rel: "zips/Head Over Heels (1987)(Ocean)[48-128K].zip".into(),
            member: Some("HOH - Side B.TAP".into()),
            size: 50,
            mtime: 1,
            unpacked: Some(40000),
        };
        let e = parse_file(&z);
        assert_eq!((e.title.as_str(), e.year.as_str(), e.publisher.as_str()), ("Head Over Heels", "1987", "Ocean"));
        assert!(e.parens.contains(&"Side B".to_string()), "{:?}", e.parens);
        assert_eq!(e.brackets, ["48-128K"]);
        assert_eq!(e.ext, "tap");
    }

    #[test]
    fn groups_titles() {
        let t = titles(&[
            "Chase H.Q/Chase H.Q. (1989)(Ocean)(128K).z80",
            "Chase H.Q/Chase H.Q. (1989)(Ocean)(128K)[a2].z80",
            "Chase H.Q/Chase H.Q. (1989)(Ocean)(48K)(Side A).tzx",
            "Chase H.Q/Chase H.Q. (1989)(Ocean)(48K)(Side B).tzx",
            "Chase H.Q/Chase H.Q. (1989)(Erbe)(48K-128K)(ES)(en)[re-release].tzx",
            // Another game of the same name and year stays apart.
            "Chess/Chess (1982)(Over the Spectrum)(16K).tzx",
            "Chess/Chess (1983)(Melbourne House)(16K)[m tzxtools].tap",
            // Versions are one title; plain names group by their title.
            "Air Apparent (2016)(Nichol, Stephen).tap",
            "Air Apparent v1.1 (2016-09-09)(Nichol, Stephen).tap",
            "Academy - Side 1.tzx",
            "Academy - Side 2.tzx",
        ]);
        let names: Vec<(&str, &str, usize)> = t.iter().map(|t| (t.title.as_str(), t.year.as_str(), t.files.len())).collect();
        assert_eq!(
            names,
            [("Academy", "", 2), ("Air Apparent", "2016", 2), ("Chase H.Q.", "1989", 5), ("Chess", "1982", 1), ("Chess", "1983", 1)]
        );
        let chase = &t[2];
        assert_eq!(chase.publisher, "Ocean");
        // Best first (zx-sweep's ranking): a plain dump, a 48K version, a
        // whole tape before a first side; the alternate last.
        let best = &chase.best().parsed;
        assert_eq!((best.dump_rank(), best.machine_rank(), best.part_rank()), (0, 0, 0), "{}", chase.best().file.rel);
        assert!(chase.files.last().unwrap().file.rel.contains("[a2]"));
        assert_eq!(t[0].best().file.rel, "Academy - Side 1.tzx");
        assert_eq!(chase.id, "local:chase h.q.|1989|ocean");
        assert!(chase.summary().starts_with("5 files · TZX, Z80"), "{}", chase.summary());
        // Search: title, publisher and year words.
        assert_eq!(search(&t, "chase ocean").len(), 1);
        assert_eq!(search(&t, "1983").len(), 1);
        assert_eq!(search(&t, "melbourne CHESS").len(), 1);
        // Titles that start with the text come first.
        let t2 = titles(&["Jet Set Willy - Manic Miner (2004)(X).tap", "Manic Miner (1983)(Bug-Byte).tap"]);
        assert_eq!(t2[search(&t2, "manic miner")[0]].title, "Manic Miner");
        assert_eq!(search(&t, "").len(), 5);
        assert!(search(&t, "zzz").is_empty());
        assert_eq!(titles_per_folder(&t, 1), [5]);
    }

    #[test]
    fn groups_a_series_title_with_its_bare_name() {
        let names = |t: &[Title]| -> Vec<(String, String, String, usize)> {
            t.iter().map(|t| (t.title.clone(), t.year.clone(), t.publisher.clone(), t.files.len())).collect()
        };
        let dizzy = "Dizzy 6 - Dizzy, Prince of the YolkFolk (1991)(Code Masters).tzx";
        // The bare name with an unknown year joins the series' title.
        let t = titles(&[dizzy, "Dizzy, Prince Of The Yolkfolk (19xx).z80"]);
        let one = vec![("Dizzy 6 - Dizzy, Prince of the YolkFolk".to_string(), "1991".to_string(), "Code Masters".to_string(), 2)];
        assert_eq!(names(&t), one);
        assert_eq!(t[0].id, "local:dizzy 6 - dizzy, prince of the yolkfolk|1991|code masters");
        // So does one of the same publisher.
        assert_eq!(names(&titles(&[dizzy, "Dizzy, Prince of the Yolkfolk (1992)(Code Masters).tap"]))[0].3, 2);
        // A known year and another publisher stay apart, and so does a
        // prefix that is not a series' number.
        assert_eq!(titles(&[dizzy, "Dizzy, Prince of the Yolkfolk (1993)(Kixx).tap"]).len(), 2);
        assert_eq!(titles(&["Dizzy - Prince of the Yolkfolk (1991)(Code Masters).tzx", "Prince of the Yolkfolk (19xx).tap"]).len(), 2);
    }

    fn touch(path: &Path, data: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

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

    /// A zip of stored members.
    fn zip(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = Vec::new();
        let mut cd = Vec::new();
        for (name, data) in members {
            let (crc, n, len, off) = (crc32(data), name.len() as u16, data.len() as u32, z.len() as u32);
            z.extend_from_slice(b"PK\x03\x04\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00");
            z.extend_from_slice(&crc.to_le_bytes());
            z.extend_from_slice(&len.to_le_bytes());
            z.extend_from_slice(&len.to_le_bytes());
            z.extend_from_slice(&n.to_le_bytes());
            z.extend_from_slice(&0u16.to_le_bytes());
            z.extend_from_slice(name.as_bytes());
            z.extend_from_slice(data);
            cd.extend_from_slice(b"PK\x01\x02\x14\x00\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00");
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&len.to_le_bytes());
            cd.extend_from_slice(&len.to_le_bytes());
            cd.extend_from_slice(&n.to_le_bytes());
            cd.extend_from_slice(&[0; 12]);
            cd.extend_from_slice(&off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let (cd_off, cd_len, count) = (z.len() as u32, cd.len() as u32, members.len() as u16);
        z.extend_from_slice(&cd);
        z.extend_from_slice(b"PK\x05\x06\x00\x00\x00\x00");
        z.extend_from_slice(&count.to_le_bytes());
        z.extend_from_slice(&count.to_le_bytes());
        z.extend_from_slice(&cd_len.to_le_bytes());
        z.extend_from_slice(&cd_off.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z
    }

    /// A TAP: a header and a 6912-byte SCREEN$ block.
    pub(super) fn tap_with_screen(fill: u8) -> Vec<u8> {
        let mut t = Vec::new();
        let mut block = |data: Vec<u8>| {
            let ck = data.iter().fold(0u8, |a, b| a ^ b);
            t.extend_from_slice(&((data.len() + 1) as u16).to_le_bytes());
            t.extend_from_slice(&data);
            t.push(ck);
        };
        let mut h = vec![0x00, 3];
        h.extend_from_slice(b"screen    ");
        h.extend_from_slice(&6912u16.to_le_bytes());
        h.extend_from_slice(&0x4000u16.to_le_bytes());
        h.extend_from_slice(&0x8000u16.to_le_bytes());
        block(h);
        let mut d = vec![0xFF];
        d.extend(std::iter::repeat_n(fill, 6912));
        block(d);
        t
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferrite-folders-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn rescan(root: &Path, old: Option<&FolderIndex>) -> (FolderIndex, ScanStats) {
        scan(root, old, &AtomicUsize::new(0), &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn incremental_rescan_and_cache() {
        let root = temp("scan");
        let cache = root.join("cache");
        let games = root.join("games");
        touch(&games.join("A/Alpha (1984)(Pub).tap"), &tap_with_screen(0x55));
        touch(&games.join("A/Alpha (1984)(Pub)[a].tzx"), b"ZXTape!\x1a\x01\x14");
        touch(&games.join("readme.txt"), b"not a game");
        touch(&games.join(".hidden/Hidden (1990)(X).tap"), b"x");
        let z = zip(&[("Beta (1985)(Other)(Side A).tap", &tap_with_screen(1)), ("Beta (1985)(Other)(Side B).tap", b"xx"), ("notes.txt", b"hi")]);
        touch(&games.join("B/Beta (1985)(Other).zip"), &z);
        touch(&games.join("B/Empty.zip"), &zip(&[("x.txt", b"x")]));

        let (first, s) = rescan(&games, None);
        assert_eq!(s.seen, 4);
        assert_eq!((s.reused, s.changed, s.zips_read, s.removed), (0, 4, 2, 0));
        let members: Vec<_> = first.files.iter().filter_map(|f| f.member.clone()).collect();
        assert_eq!(members, ["Beta (1985)(Other)(Side A).tap", "Beta (1985)(Other)(Side B).tap", ""]);
        let t = group(&[&first]);
        assert_eq!(t.iter().map(|t| (t.title.as_str(), t.files.len())).collect::<Vec<_>>(), [("Alpha", 2), ("Beta", 2)]);

        // The cache round trip.
        save_cache(&cache, &first).unwrap();
        let back = load_cache(&cache, &games).expect("cached");
        assert_eq!(back, first);
        assert!(load_cache(&cache, &root).is_none(), "another folder's cache");

        // Nothing changed: everything reused, no zip opened.
        let (second, s) = rescan(&games, Some(&back));
        assert_eq!((s.reused, s.changed, s.zips_read, s.removed), (5, 0, 0, 0));
        assert_eq!(second.files, first.files);

        // A changed zip is read again, a new file added, one removed.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let z2 = zip(&[("Beta (1985)(Other)(Side A).tap", &tap_with_screen(1))]);
        touch(&games.join("B/Beta (1985)(Other).zip"), &z2);
        touch(&games.join("C/Gamma (1986)(Pub)(128K).z80"), &[0; 40]);
        std::fs::remove_file(games.join("A/Alpha (1984)(Pub)[a].tzx")).unwrap();
        let (third, s) = rescan(&games, Some(&second));
        // (The changed zip's old members are replaced, not counted as gone.)
        assert_eq!((s.changed, s.zips_read, s.removed), (2, 1, 1), "{s:?}");
        assert_eq!(s.reused, 2);
        let t = group(&[&third]);
        assert_eq!(
            t.iter().map(|t| (t.title.as_str(), t.files.len())).collect::<Vec<_>>(),
            [("Alpha", 1), ("Beta", 1), ("Gamma", 1)]
        );

        // Files and screens: a tape's SCREEN$, a zipped one.
        let alpha = &t[0];
        let (name, data) = read_file(&games, &alpha.best().file).unwrap();
        assert_eq!(screen_of(&name, &data).unwrap(), vec![0x55; 6912]);
        let (name, data) = read_file(&games, &t[1].best().file).unwrap();
        assert_eq!(name, "Beta (1985)(Other)(Side A).tap");
        assert_eq!(screen_of(&name, &data).unwrap(), vec![1; 6912]);
        assert!(screen_of("x.dsk", &data).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A zip's member is read back whole, and the machine loads it.
    #[test]
    fn zip_member_loads() {
        let tape = tap_with_screen(0x38);
        let z = zip(&[("readme.txt", b"hello"), ("Game (1984)(X).tap", &tape)]);
        assert_eq!(zip_members(&z), [("readme.txt".to_string(), 5), ("Game (1984)(X).tap".to_string(), tape.len() as u64)]);
        assert_eq!(zip_member(&z, "Game (1984)(X).tap").as_deref(), Some(&tape[..]));
        assert!(zip_member(&z, "missing.tap").is_none());
        assert!(zip_members(b"not a zip").is_empty());
        let mut m = zx::Machine::new(zx::Model::Spectrum48k);
        let info = m.load_file("Game (1984)(X).tap", &zip_member(&z, "Game (1984)(X).tap").unwrap()).unwrap();
        assert_eq!(info.kind, zx::LoadKind::Tape);
    }

    #[test]
    fn snapshot_screens() {
        // .sna: the screen follows the 27-byte header.
        let mut sna = vec![0u8; 27 + 49152];
        sna[27..27 + 6912].fill(7);
        assert_eq!(screen_of("a.sna", &sna).unwrap(), vec![7; 6912]);
        // .z80 version 1, compressed: ED ED 255 9 ... then the rest.
        let mut z = vec![0u8; 30];
        z[6] = 0x00;
        z[7] = 0x80; // PC
        z[12] = 0x20; // compressed
        let mut left = 6912;
        while left > 0 {
            let n = left.min(255);
            z.extend_from_slice(&[0xED, 0xED, n as u8, 9]);
            left -= n;
        }
        z.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(screen_of("a.z80", &z).unwrap(), vec![9; 6912]);
        // .z80 version 2: page 8, stored.
        let mut z = vec![0u8; 32 + 23];
        z[30] = 23;
        z.extend_from_slice(&0xFFFFu16.to_le_bytes());
        z.push(4);
        z.extend(std::iter::repeat_n(1, 16384));
        z.extend_from_slice(&0xFFFFu16.to_le_bytes());
        z.push(8);
        z.extend(std::iter::repeat_n(3, 16384));
        assert_eq!(screen_of("b.z80", &z).unwrap(), vec![3; 6912]);
        assert!(screen_of("c.z80", &[0; 10]).is_none());
    }

    /// Scale: 4,000 titles of 3 files each (12,000 files) index, group and
    /// rescan quickly; a rescan reuses everything.
    #[test]
    fn scale() {
        let root = temp("scale");
        for i in 0..4000 {
            let d = root.join(format!("T{:02}/Title {i} ({})(Pub {})", i % 50, 1982 + i % 10, i % 7));
            for (n, ext) in [("(Side A)", "tzx"), ("(Side B)", "tzx"), ("[a]", "tap")] {
                let path = d.join(format!("Title {i} ({})(Pub {}){n}.{ext}", 1982 + i % 10, i % 7));
                touch(&path, b"x");
            }
        }
        let t0 = std::time::Instant::now();
        let (idx, s) = rescan(&root, None);
        let scanned = t0.elapsed();
        assert_eq!(s.seen, 12_000);
        let t1 = std::time::Instant::now();
        let t = group(&[&idx]);
        let grouped = t1.elapsed();
        assert_eq!(t.len(), 4000);
        assert!(t.iter().all(|t| t.files.len() == 3));
        let t2 = std::time::Instant::now();
        assert_eq!(search(&t, "title 3999").len(), 1);
        let searched = t2.elapsed();
        let (_, s2) = rescan(&root, Some(&idx));
        assert_eq!((s2.reused, s2.changed), (12_000, 0));
        let cache = root.join("..").join(format!("ferrite-folders-scale-cache-{}", std::process::id()));
        save_cache(&cache, &idx).unwrap();
        let bytes = std::fs::metadata(cache_path(&cache, &root)).unwrap().len();
        eprintln!("scale: scan {scanned:?}, group {grouped:?}, search {searched:?}, rescan {} ms, cache {bytes} bytes", s2.millis);
        assert!(grouped.as_secs_f32() < 5.0 && searched.as_millis() < 500);
        let _ = std::fs::remove_dir_all(&cache);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Wait for a reply of the folder workers (at most 10 s).
    fn wait_reply(svc: &FolderService, want: impl Fn(&LocalReply) -> bool) -> Option<LocalReply> {
        let t0 = std::time::Instant::now();
        while t0.elapsed() < Duration::from_secs(10) {
            if let Some(r) = svc.poll().into_iter().find(|r| want(r)) {
                return Some(r);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// A title's screen is kept in the image cache: the next service (the
    /// next start) has it without reading the file, a changed file reads
    /// it again, and "no screen" is remembered too.
    #[test]
    fn screens_persist_in_the_image_cache() {
        let root = temp("screen-cache");
        let games = root.join("games");
        let images = root.join("images");
        touch(&games.join("Alpha (1984)(Pub).tap"), &tap_with_screen(0x55));
        touch(&games.join("Beta (1985)(Pub).dsk"), b"not a screen");
        let idx = rescan(&games, None).0;
        let titles = group(&[&idx]);
        let job = |t: &Title| ScreenJob {
            id: t.id.clone(),
            files: screen_candidates(t).into_iter().map(|f| (games.clone(), f.file.clone())).collect(),
        };
        let noop: crate::library::Waker = Arc::new(|| {});
        let screen = |svc: &FolderService, j: ScreenJob| {
            let id = j.id.clone();
            svc.screen_first(j);
            match wait_reply(svc, |r| matches!(r, LocalReply::Screen { id: x, .. } if *x == id)) {
                Some(LocalReply::Screen { image, .. }) => image.map(|(_, image)| image),
                _ => panic!("no screen reply"),
            }
        };
        let svc = FolderService::new(root.join("index"), noop.clone());
        svc.set_screen_cache(images.clone());
        let first = screen(&svc, job(&titles[0])).expect("the tape's screen");
        assert_eq!((first.width, first.height), (256, 192));
        assert!(screen(&svc, job(&titles[1])).is_none(), "a disk has no cheap screen");
        let kept = screen_cache_path(&images, &job(&titles[0]));
        assert_eq!(std::fs::metadata(&kept).unwrap().len(), 6913, "{}", kept.display());
        assert!(kept.starts_with(images.join("thumbs")), "in the image cache's thumbs/");
        assert_eq!(std::fs::metadata(screen_cache_path(&images, &job(&titles[1]))).unwrap().len(), 0);
        drop(svc);
        // The next start: the file is unreadable now, the cache answers.
        std::fs::write(games.join("Alpha (1984)(Pub).tap"), b"gone").unwrap();
        let mut stale = job(&titles[0]);
        let svc = FolderService::new(root.join("index"), noop);
        svc.set_screen_cache(images.clone());
        let again = screen(&svc, job(&titles[0])).expect("from the cache");
        assert_eq!(again.data, first.data);
        assert_eq!(cached_screen(&images, &job(&titles[1])), Some(None));
        // A changed file (size or time) is another key: read again.
        stale.files[0].1.size += 1;
        assert_ne!(screen_cache_path(&images, &stale), kept);
        assert!(screen(&svc, stale).is_none(), "the changed file has no screen now");
        drop(svc);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Catalogue matches are kept in the folder index (and survive a
    /// rescan); grouping gives them to the titles.
    #[test]
    fn matches_are_kept_in_the_index() {
        let root = temp("matches");
        let games = root.join("games");
        touch(&games.join("Alpha (1984)(Pub).tap"), &tap_with_screen(0x11));
        touch(&games.join("Beta (1985)(Pub).tap"), &tap_with_screen(0x22));
        let noop: crate::library::Waker = Arc::new(|| {});
        let svc = FolderService::new(root.join("index"), noop.clone());
        svc.set_folders(vec![games.clone()]);
        svc.scan(games.clone(), true);
        let titles = |svc: &FolderService, want: &dyn Fn(&[Title]) -> bool| -> Arc<Vec<Title>> {
            match wait_reply(svc, |r| matches!(r, LocalReply::Titles { titles, .. } if want(titles))) {
                Some(LocalReply::Titles { titles, .. }) => titles,
                _ => panic!("no titles"),
            }
        };
        let t = titles(&svc, &|t| t.len() == 2);
        assert!(t.iter().all(|t| t.catalogue.is_none()));
        svc.store_matches(vec![(t[0].id.clone(), "0001234".into()), (t[1].id.clone(), String::new())]);
        let t = titles(&svc, &|t| t.iter().any(|t| t.catalogue.is_some()));
        assert_eq!(t[0].zxdb_id(), Some("0001234"));
        assert_eq!((t[1].catalogue.as_deref(), t[1].zxdb_id()), (Some(""), None));
        drop(svc);
        let idx = load_cache(&root.join("index"), &games).unwrap();
        assert_eq!(idx.matches.get(&t[0].id).map(String::as_str), Some("0001234"));
        // A rescan keeps them.
        let svc = FolderService::new(root.join("index"), noop);
        svc.set_folders(vec![games.clone()]);
        svc.scan(games.clone(), true);
        let _ = wait_reply(&svc, |r| matches!(r, LocalReply::Scanned { .. })).expect("rescanned");
        drop(svc);
        let idx = load_cache(&root.join("index"), &games).unwrap();
        assert_eq!(idx.matches.len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

}
