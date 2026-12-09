//! The local catalogue: a copy of ZXDB (`ZXDB_mysql.sql.zip` from
//! github.com/zxdb/ZXDB) turned into a compact index in the cache
//! directory, searched without the network.
//!
//! ```text
//! <cache_dir>/zxdb/
//!   ZXDB_mysql.sql.zip   the dump as downloaded (kept to rebuild the index)
//!   catalogue.idx        the index (versioned, checksummed)
//! ```
//!
//! Nothing of ZXDB is bundled with Ferrite: both files exist only after the
//! user asked for the download, and `Library::remove_catalogue` deletes
//! them. The dump is untrusted input, read by [`crate::sql`] (no SQL is
//! executed).

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::entry::{self, Availability, Entry, FileKind, GameFile, Screen, ScreenKind, SearchPage, Summary, web_page};
use crate::query::{MachineFilter, Query, Sort};
use crate::sql::{DumpReader, Row};
use crate::LibError;

/// Where the dump is downloaded from (on the user's click only).
pub const CATALOGUE_URL: &str = "https://github.com/zxdb/ZXDB/raw/master/ZXDB_mysql.sql.zip";
/// The dump's size when this was written, for the button's label.
pub const CATALOGUE_APPROX_MB: u32 = 27;

pub(crate) const DIR: &str = "zxdb";
pub(crate) const ZIP_NAME: &str = "ZXDB_mysql.sql.zip";
pub(crate) const INDEX_NAME: &str = "catalogue.idx";

const MAGIC: &[u8; 8] = b"FZXDBIDX";
/// Bump when the index layout or its contents change: old indexes are
/// rebuilt from the kept dump.
pub const INDEX_VERSION: u32 = 1;

const NONE: u32 = u32::MAX;

/// What the catalogue is and where it came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CatalogueInfo {
    /// Date of the dump inside the zip ("2026-12-01").
    pub dump_date: Option<String>,
    /// Bytes of the downloaded zip.
    pub source_size: u64,
    /// ETag of the download, to check for a newer one.
    pub etag: Option<String>,
    /// Entries in the catalogue and how many may be downloaded.
    pub entries: u32,
    pub available: u32,
    /// Bytes of the index file.
    pub index_size: u64,
    /// When the index was built (seconds since 1970).
    pub built: u64,
}

/// Result of "Check for a newer catalogue".
#[derive(Clone, Debug, PartialEq)]
pub enum CatalogueCheck {
    UpToDate,
    /// A different file is published; `size` in bytes when known.
    Newer { size: Option<u64> },
}

/// Phases of a catalogue job, for progress reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Download,
    Read,
    Index,
}

// ------------------------------------------------------------ the index

struct CRelease {
    seq: u16,
    year: u16,
    publishers: Vec<u32>,
}

struct CFile {
    seq: u16,
    link: String,
    size: u32,
    filetype: u32,
    format: u32,
    language: u32,
    scheme: u32,
    origin: u32,
    comments: String,
}

struct CEntry {
    id: u32,
    title: String,
    machine: u32,
    genre: u32,
    avail: u32,
    language: u32,
    players: u8,
    year: u16,
    /// Score x 100 (0: none).
    score: u16,
    votes: u32,
    /// A modified version of another title (ranks below originals).
    is_mod: bool,
    aliases: Vec<String>,
    publishers: Vec<u32>,
    authors: Vec<u32>,
    releases: Vec<CRelease>,
    files: Vec<CFile>,
    controls: Vec<u32>,
    features: Vec<u32>,
    requires: Vec<u32>,
    remarks: String,
    known_errors: String,
}

/// Search keys of an entry (normalised, built at load).
struct Keys {
    title: String,
    aliases: Vec<String>,
    people: String,
    software: bool,
}

pub struct Catalogue {
    pub info: CatalogueInfo,
    dict: Vec<String>,
    entries: Vec<CEntry>,
    keys: Vec<Keys>,
    /// Normalised titles and aliases to entries (built on first match).
    by_title: std::sync::OnceLock<std::collections::HashMap<String, Vec<usize>>>,
}

/// A stable, ordered view of a local search. Only the indices are materialised;
/// card metadata and artwork links are expanded as a title enters the viewport.
pub struct CatalogueMatches {
    catalogue: std::sync::Arc<Catalogue>,
    indices: Vec<usize>,
}

impl CatalogueMatches {
    pub fn len(&self) -> usize { self.indices.len() }
    pub fn is_empty(&self) -> bool { self.indices.is_empty() }

    pub fn title(&self, i: usize) -> Option<&str> {
        Some(&self.catalogue.entries[*self.indices.get(i)?].title)
    }

    pub fn id(&self, i: usize) -> Option<String> {
        Some(format!("{:07}", self.catalogue.entries[*self.indices.get(i)?].id))
    }

    pub fn position(&self, id: &str) -> Option<usize> {
        let id = id.parse::<u32>().ok()?;
        let entry = self.catalogue.entries.binary_search_by_key(&id, |e| e.id).ok()?;
        self.indices.iter().position(|&index| index == entry)
    }

    pub fn summary(&self, i: usize) -> Option<Summary> {
        Some(self.catalogue.summary(&self.catalogue.entries[*self.indices.get(i)?]))
    }
}

/// A title as a file name gives it, normalised for matching: TOSEC's
/// "Hobbit, The" is "the hobbit".
pub fn match_key(title: &str) -> String {
    let n = normalize(title);
    for art in ["the", "a", "an", "el", "la", "le", "les", "die", "der", "das"] {
        if let Some(head) = n.strip_suffix(&format!(" {art}")) {
            return format!("{art} {head}");
        }
    }
    n
}

/// The ZXDB file types whose files are the program itself (the ZXInfo API
/// lists them under releases; everything else is an additional download).
fn is_program_type(t: &str) -> bool {
    matches!(
        t,
        "Tape image"
            | "Snapshot image"
            | "Disk image"
            | "Computer/ZX Interface 2 cartridge ROM image dump"
            | "DOCK cartridge ROM image dump"
            | "Covertape version"
            | "BUGFIX tape image"
    )
}

const GAME_TYPES: &[&str] =
    &["Adventure Game", "Arcade Game", "Casual Game", "Game", "Puzzle Game", "Sport Game", "Strategy Game"];

/// Machine types of `MachineFilter::Any`: the Spectrum models Ferrite
/// emulates, and the Pentagon / Scorpion.
const SPECTRUM_TYPES: &[&str] = &[
    "ZX-Spectrum 16K",
    "ZX-Spectrum 16K/48K",
    "ZX-Spectrum 48K",
    "ZX-Spectrum 48K/128K",
    "ZX-Spectrum 128K",
    "ZX-Spectrum 128K (load in USR0 mode)",
    "ZX-Spectrum 128 +2",
    "ZX-Spectrum 128 +2A/+3",
    "ZX-Spectrum 128 +2B",
    "ZX-Spectrum 128 +3",
    "Pentagon 128",
    "Scorpion",
];

/// Lowercase words of letters and digits, accents folded.
pub(crate) fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = true;
    for c in s.chars() {
        let c = fold(c);
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            space = false;
        } else if c == '\'' || c == '’' {
            // "Don't" == "Dont"
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a',
        'ç' | 'Ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i',
        'ñ' | 'Ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'u',
        'ý' | 'ÿ' | 'Ý' => 'y',
        c => c,
    }
}

impl Catalogue {
    fn s(&self, i: u32) -> Option<&str> {
        if i == NONE { None } else { self.dict.get(i as usize).map(String::as_str).filter(|s| !s.is_empty()) }
    }

    fn names(&self, v: &[u32]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for &i in v {
            if let Some(n) = self.s(i)
                && !out.iter().any(|x| x == n)
            {
                out.push(n.to_string());
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The entry a title from a file name is (TOSEC: title, year,
    /// publisher): its id, or None. The normalised title (or an alias) must
    /// be the same, and the year (of any release) or the publisher (of any
    /// release, either name containing the other) must agree; the best
    /// agreement wins, originals before mods. A tie is no match.
    pub fn match_title(&self, title: &str, year: Option<u16>, publisher: &str) -> Option<String> {
        let map = self.by_title.get_or_init(|| {
            let mut m: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
            for (i, k) in self.keys.iter().enumerate() {
                if !k.software {
                    continue;
                }
                for t in std::iter::once(&k.title).chain(&k.aliases) {
                    let v = m.entry(t.clone()).or_default();
                    if !v.contains(&i) {
                        v.push(i);
                    }
                }
            }
            m
        });
        // TOSEC names a series' part "Dizzy 6 - Dizzy, Prince of the
        // YolkFolk": the whole title first, then the part after " - ".
        let tail = title.split_once(" - ").map(|(_, t)| t).filter(|t| !t.trim().is_empty());
        let cands = [Some(title), tail].into_iter().flatten().find_map(|t| map.get(&match_key(t)))?;
        let publisher = normalize(publisher);
        let mut best: Option<(u8, bool, usize)> = None;
        let mut tie = false;
        for &i in cands {
            let e = &self.entries[i];
            let years_ok = year.is_some_and(|y| e.year == y || e.releases.iter().any(|r| r.year == y));
            let pubs = e.publishers.iter().chain(e.releases.iter().flat_map(|r| &r.publishers));
            let pub_ok = !publisher.is_empty()
                && pubs.filter_map(|&p| self.s(p)).map(normalize).any(|p| {
                    !p.is_empty() && (p == publisher || p.contains(&publisher) || publisher.contains(&p))
                });
            let score = 2 * years_ok as u8 + 2 * pub_ok as u8;
            if score == 0 {
                continue;
            }
            let rank = (score, !e.is_mod, i);
            match best {
                Some(b) if (b.0, b.1) > (rank.0, rank.1) => {}
                Some(b) if (b.0, b.1) == (rank.0, rank.1) => tie = true,
                _ => {
                    best = Some(rank);
                    tie = false;
                }
            }
        }
        if tie {
            return None;
        }
        best.map(|(_, _, i)| format!("{:07}", self.entries[i].id))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn find(&self, id: u32) -> Option<&CEntry> {
        self.entries.binary_search_by_key(&id, |e| e.id).ok().map(|i| &self.entries[i])
    }

    fn availability(&self, e: &CEntry) -> Availability {
        Availability::parse(self.s(e.avail))
    }

    fn build_keys(&mut self) {
        let keys: Vec<Keys> = self
            .entries
            .iter()
            .map(|e| {
                let mut people = String::new();
                for &p in e.publishers.iter().chain(&e.authors).chain(e.releases.iter().flat_map(|r| &r.publishers)) {
                    if let Some(n) = self.s(p) {
                        people.push_str(&normalize(n));
                        people.push('\u{1}');
                    }
                }
                let genre = self.s(e.genre).unwrap_or("");
                Keys {
                    title: normalize(&e.title),
                    aliases: e.aliases.iter().map(|a| normalize(a)).filter(|a| !a.is_empty()).collect(),
                    people,
                    software: !(genre.starts_with("Hardware") || genre.starts_with("Book")),
                }
            })
            .collect();
        self.keys = keys;
    }

    // -------------------------------------------------------- mapping

    fn screens(&self, e: &CEntry) -> Vec<Screen> {
        let mut out = Vec::new();
        for f in &e.files {
            let kind = match self.s(f.filetype) {
                Some("Loading screen") => ScreenKind::Loading,
                Some("Running screen") => ScreenKind::Running,
                _ => continue,
            };
            if entry::inner_extension(&f.link) == "scr" {
                out.push(Screen { kind, scr_path: Some(f.link.clone()), image_path: None });
            } else {
                out.push(Screen { kind, scr_path: None, image_path: Some(f.link.clone()) });
            }
        }
        out
    }

    fn game_file(&self, e: &CEntry, f: &CFile, program: bool) -> GameFile {
        let type_name = self.s(f.filetype).unwrap_or("").to_string();
        let format = self.s(f.format).unwrap_or("").to_string();
        let publisher = if program {
            e.releases
                .iter()
                .find(|r| r.seq == f.seq)
                .and_then(|r| r.publishers.first())
                .or(e.publishers.first())
                .and_then(|&p| self.s(p))
                .map(str::to_string)
        } else {
            None
        };
        GameFile {
            kind: FileKind::classify(&type_name, &format, &f.link),
            path: f.link.clone(),
            size: (f.size != NONE).then_some(f.size as u64),
            type_name,
            format,
            origin: self.s(f.origin).map(str::to_string),
            comments: Some(f.comments.clone()).filter(|c| !c.is_empty()),
            encoding: self.s(f.scheme).filter(|s| *s != "None" && *s != "Undetermined").map(str::to_string),
            language: self.s(f.language).map(str::to_string),
            release: program.then_some(f.seq as u32),
            publisher,
        }
    }

    fn entry(&self, e: &CEntry) -> Entry {
        let id = format!("{:07}", e.id);
        let genre = self.s(e.genre).map(str::to_string);
        let (genre_type, genre_subtype) = match genre.as_deref().map(|g| g.split_once(": ")) {
            Some(Some((t, s))) => (Some(t.to_string()), Some(s.to_string())),
            Some(None) => (genre.clone(), None),
            None => (None, None),
        };
        let content_type = match genre.as_deref() {
            Some(g) if g.starts_with("Hardware") => "HARDWARE",
            Some(g) if g.starts_with("Book") => "BOOK",
            _ => "SOFTWARE",
        };
        let mut files = Vec::new();
        let mut additional = Vec::new();
        for f in &e.files {
            let program = self.s(f.filetype).is_some_and(is_program_type);
            if program {
                files.push(self.game_file(e, f, true));
            } else {
                additional.push(self.game_file(e, f, false));
            }
        }
        Entry {
            web_page: web_page(&id),
            title: e.title.clone(),
            year: (e.year != 0).then_some(e.year),
            publishers: self.names(&e.publishers),
            authors: self.names(&e.authors),
            genre,
            genre_type,
            genre_subtype,
            machine_type: self.s(e.machine).map(str::to_string),
            availability: self.availability(e),
            score: (e.score != 0).then_some(e.score as f32 / 100.0),
            votes: (e.score != 0).then_some(e.votes),
            controls: self.names(&e.controls),
            requires_hardware: self.names(&e.requires),
            features: self.names(&e.features),
            players: (e.players > 0).then_some(e.players as u32),
            language: self.s(e.language).map(str::to_string),
            content_type: Some(content_type.to_string()),
            remarks: Some(entry::strip_links(&e.remarks)).filter(|s| !s.is_empty()),
            known_errors: Some(entry::strip_links(&e.known_errors)).filter(|s| !s.is_empty()),
            screens: self.screens(e),
            covers: entry::covers_of(&additional),
            files,
            additional,
            id,
        }
    }

    fn summary(&self, e: &CEntry) -> Summary {
        let id = format!("{:07}", e.id);
        Summary {
            web_page: web_page(&id),
            title: e.title.clone(),
            year: (e.year != 0).then_some(e.year),
            publishers: self.names(&e.publishers),
            genre: self.s(e.genre).map(str::to_string),
            machine_type: self.s(e.machine).map(str::to_string),
            availability: self.availability(e),
            score: (e.score != 0).then_some(e.score as f32 / 100.0),
            votes: (e.score != 0).then_some(e.votes),
            screens: self.screens(e),
            covers: self.covers(e),
            id,
        }
    }

    fn covers(&self, e: &CEntry) -> Vec<entry::Cover> {
        let inlays: Vec<GameFile> = e
            .files
            .iter()
            .filter(|f| self.s(f.filetype).is_some_and(|t| t.starts_with("Inlay") || t.contains("cartridge box scan")))
            .map(|f| self.game_file(e, f, false))
            .collect();
        entry::covers_of(&inlays)
    }

    /// The full record of an entry ("26600" or "0026600").
    pub fn details(&self, id: &str) -> Result<Entry, LibError> {
        let n: u32 = id.trim().parse().map_err(|_| LibError::NotFound(format!("invalid entry id {id:?}")))?;
        self.find(n).map(|e| self.entry(e)).ok_or_else(|| LibError::NotFound(format!("no entry {n:07}")))
    }

    // -------------------------------------------------------- search

    fn passes(&self, i: usize, q: &Query) -> bool {
        let e = &self.entries[i];
        if !self.keys[i].software {
            return false;
        }
        let machine = self.s(e.machine).unwrap_or("");
        let ok_machine = match q.machine {
            MachineFilter::Any => SPECTRUM_TYPES.contains(&machine),
            m => m.api_values().contains(&machine),
        };
        if !ok_machine {
            return false;
        }
        if let Some(g) = q.genre.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
            let genre = self.s(e.genre).unwrap_or("");
            let gtype = genre.split(": ").next().unwrap_or("");
            let ok = if g == "GAMES" { GAME_TYPES.contains(&gtype) } else { gtype == g || genre == g };
            if !ok {
                return false;
            }
        }
        if q.year_from.is_some() || q.year_to.is_some() {
            if e.year == 0 {
                return false;
            }
            let (mut a, mut b) = (q.year_from.unwrap_or(0), q.year_to.unwrap_or(u16::MAX));
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            if e.year < a || e.year > b {
                return false;
            }
        }
        if q.only_available && !self.availability(e).is_distributable() {
            return false;
        }
        true
    }

    /// Relevance of entry `i` for the words `terms` (None: no match).
    fn relevance(&self, i: usize, phrase: &str, terms: &[&str]) -> Option<i32> {
        let k = &self.keys[i];
        let in_words = |hay: &str, t: &str| hay.split([' ', '\u{1}']).any(|w| w.starts_with(t));
        let mut best = if k.title == phrase {
            1000
        } else if k.title.starts_with(phrase) {
            800
        } else if terms.iter().all(|t| in_words(&k.title, t)) {
            600
        } else if terms.iter().all(|t| k.title.contains(t)) {
            500
        } else {
            0
        };
        if best < 400 {
            for a in &k.aliases {
                if a == phrase || terms.iter().all(|t| in_words(a, t)) {
                    best = 400;
                    break;
                }
            }
        }
        if best == 0 {
            let all = |t: &&str| {
                in_words(&k.title, t) || k.aliases.iter().any(|a| in_words(a, t)) || in_words(&k.people, t)
            };
            if terms.iter().all(all) {
                best = 200;
            }
        }
        if best == 0 {
            return None;
        }
        if self.entries[i].is_mod {
            best -= 50;
        }
        Some(best)
    }

    /// Indices of the entries matching `q`, in the asked order.
    fn matches(&self, q: &Query) -> Vec<usize> {
        let phrase = normalize(&q.text);
        let terms: Vec<&str> = phrase.split(' ').filter(|t| !t.is_empty()).collect();
        let mut hits: Vec<(usize, i32)> = (0..self.entries.len())
            .filter(|&i| self.passes(i, q))
            .filter_map(|i| if terms.is_empty() { Some((i, 0)) } else { self.relevance(i, &phrase, &terms).map(|r| (i, r)) })
            .collect();
        let title = |i: usize| (&self.keys[i].title, self.entries[i].id);
        let year = |i: usize| match self.entries[i].year {
            0 => u16::MAX,
            y => y,
        };
        match q.sort {
            // Best match; then the better known title (more votes), the
            // shorter title, A to Z.
            Sort::Relevance => hits.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then(self.entries[b.0].votes.cmp(&self.entries[a.0].votes))
                    .then(self.keys[a.0].title.len().cmp(&self.keys[b.0].title.len()))
                    .then(title(a.0).cmp(&title(b.0)))
            }),
            Sort::Title => hits.sort_by(|a, b| title(a.0).cmp(&title(b.0))),
            Sort::Year => hits.sort_by(|a, b| year(a.0).cmp(&year(b.0)).then(title(a.0).cmp(&title(b.0)))),
            Sort::YearNewest => hits.sort_by(|a, b| {
                let (ya, yb) = (self.entries[a.0].year, self.entries[b.0].year);
                yb.cmp(&ya).then(title(a.0).cmp(&title(b.0)))
            }),
            Sort::Score => hits.sort_by(|a, b| {
                let (ea, eb) = (&self.entries[a.0], &self.entries[b.0]);
                eb.score.cmp(&ea.score).then(eb.votes.cmp(&ea.votes)).then(title(a.0).cmp(&title(b.0)))
            }),
        }
        hits.into_iter().map(|(i, _)| i).collect()
    }

    pub(crate) fn browse(self: std::sync::Arc<Self>, q: &Query) -> CatalogueMatches {
        CatalogueMatches { indices: self.matches(q), catalogue: self }
    }

    /// One page of results.
    pub fn search(&self, q: &Query) -> SearchPage {
        let size = q.effective_page_size();
        let all = self.matches(q);
        let start = (q.page as usize).saturating_mul(size as usize);
        let hits = all.iter().skip(start).take(size as usize).map(|&i| self.summary(&self.entries[i])).collect();
        SearchPage { total: all.len() as u64, page: q.page, page_size: size, hits }
    }

    /// `count` random entries matching the query's filters and text.
    pub fn random(&self, q: &Query, count: u32, mut next: impl FnMut() -> u64) -> Vec<Summary> {
        let mut all = self.matches(q);
        let n = (count as usize).min(all.len());
        for i in 0..n {
            let j = i + (next() % (all.len() - i) as u64) as usize;
            all.swap(i, j);
        }
        all[..n].iter().map(|&i| self.summary(&self.entries[i])).collect()
    }

    /// Entries and "Available" entries.
    pub fn counts(&self) -> (u32, u32) {
        let avail = self.entries.iter().filter(|e| self.availability(e).is_distributable()).count();
        (self.entries.len() as u32, avail as u32)
    }

    /// Every file link of every entry (for checks).
    pub fn file_links(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().flat_map(|e| e.files.iter().map(move |f| (e.title.as_str(), f.link.as_str())))
    }
}

// ------------------------------------------------------------ building

/// An `entries` row: id, title, machine, players, genre, availability, language.
type RawEntry = (u32, String, Option<String>, u8, Option<String>, Option<String>, Option<String>);

#[derive(Default)]
struct Raw {
    entries: Vec<RawEntry>,
    releases: HashMap<(u32, u16), u16>,
    /// (download id, entry, seq, link, size, filetype, language, scheme, source, comments)
    downloads: Vec<RawDl>,
    lookups: HashMap<&'static str, HashMap<String, String>>,
    extensions: Vec<(String, String)>,
    labels: HashMap<u32, String>,
    authors: Vec<(u32, u32, u16)>,
    publishers: Vec<(u32, u16, u32, u16)>,
    aliases: Vec<(u32, u16, String)>,
    scores: HashMap<u32, (u16, u32)>,
    tags: HashMap<u32, (String, String)>,
    members: Vec<(u32, u32)>,
    notes: Vec<(u32, String, String)>,
    relations: Vec<(u32, u32, String)>,
}

struct RawDl {
    id: u32,
    entry: u32,
    seq: u16,
    link: String,
    size: Option<u32>,
    filetype: Option<String>,
    language: Option<String>,
    scheme: Option<String>,
    source: Option<String>,
    comments: Option<String>,
}

const LOOKUPS: &[&str] =
    &["filetypes", "availabletypes", "genretypes", "machinetypes", "schemetypes", "sourcetypes", "languages"];

const TABLES: &[&str] = &[
    "entries",
    "releases",
    "downloads",
    "extensions",
    "labels",
    "authors",
    "publishers",
    "aliases",
    "scores",
    "tags",
    "members",
    "notes",
    "relations",
];

fn num<T: std::str::FromStr>(r: &Row, col: &str) -> Option<T> {
    r.get(col).and_then(|v| v.trim().parse().ok())
}

fn need<T: std::str::FromStr>(r: &Row, col: &str) -> Result<T, LibError> {
    num(r, col).ok_or_else(|| LibError::Parse(format!("`{}`: a row without a valid `{col}`", r.table)))
}

fn text(r: &Row, col: &str) -> Option<String> {
    r.get(col).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

impl Raw {
    fn add(&mut self, r: &Row) -> Result<(), LibError> {
        match r.table {
            "entries" => self.entries.push((
                need(r, "id")?,
                text(r, "title").unwrap_or_default(),
                text(r, "machinetype_id"),
                num(r, "max_players").unwrap_or(0),
                text(r, "genretype_id"),
                text(r, "availabletype_id"),
                text(r, "language_id"),
            )),
            "releases" => {
                let year: u16 = num(r, "release_year").unwrap_or(0);
                self.releases.insert((need(r, "entry_id")?, need(r, "release_seq")?), year);
            }
            "downloads" => self.downloads.push(RawDl {
                id: num(r, "id").unwrap_or(0),
                entry: need(r, "entry_id")?,
                seq: num(r, "release_seq").unwrap_or(0),
                link: text(r, "file_link").unwrap_or_default(),
                size: num(r, "file_size"),
                filetype: text(r, "filetype_id"),
                language: text(r, "language_id"),
                scheme: text(r, "schemetype_id"),
                source: text(r, "sourcetype_id"),
                comments: text(r, "comments"),
            }),
            "extensions" => {
                if let (Some(e), Some(t)) = (text(r, "ext"), text(r, "text")) {
                    self.extensions.push((e.to_ascii_lowercase(), t));
                }
            }
            "labels" => {
                self.labels.insert(need(r, "id")?, text(r, "name").unwrap_or_default());
            }
            "authors" => self.authors.push((need(r, "entry_id")?, need(r, "label_id")?, num(r, "author_seq").unwrap_or(0))),
            "publishers" => self.publishers.push((
                need(r, "entry_id")?,
                num(r, "release_seq").unwrap_or(0),
                need(r, "label_id")?,
                num(r, "publisher_seq").unwrap_or(0),
            )),
            "aliases" => {
                if let Some(t) = text(r, "title") {
                    self.aliases.push((need(r, "entry_id")?, num(r, "release_seq").unwrap_or(0), t));
                }
            }
            "scores" => {
                let e: u32 = need(r, "entry_id")?;
                let score: f32 = num(r, "score").unwrap_or(0.0);
                let votes: u32 = num(r, "votes").unwrap_or(0);
                let s = (score.clamp(0.0, 10.0) * 100.0).round() as u16;
                // Keep the score with the most votes when several sites have one.
                if votes > 0 && self.scores.get(&e).is_none_or(|x| x.1 < votes) {
                    self.scores.insert(e, (s, votes));
                }
            }
            "tags" => {
                self.tags.insert(need(r, "id")?, (text(r, "name").unwrap_or_default(), text(r, "tagtype_id").unwrap_or_default()));
            }
            "members" => self.members.push((need(r, "tag_id")?, need(r, "entry_id")?)),
            "notes" => {
                if let (Some(e), Some(t), Some(x)) = (num(r, "entry_id"), text(r, "notetype_id"), text(r, "text")) {
                    self.notes.push((e, t, x));
                }
            }
            "relations" => {
                self.relations.push((need(r, "entry_id")?, need(r, "original_id")?, text(r, "relationtype_id").unwrap_or_default()))
            }
            t => {
                if let Some(&name) = LOOKUPS.iter().find(|&&n| n == t)
                    && let (Some(id), Some(txt)) = (text(r, "id"), r.get("text"))
                {
                    self.lookups.entry(name).or_default().insert(id, txt.to_string());
                }
            }
        }
        Ok(())
    }

    fn finish(mut self, mut info: CatalogueInfo) -> Result<Catalogue, LibError> {
        if self.entries.is_empty() {
            return Err(LibError::Parse("the dump has no `entries` rows: not a ZXDB dump".into()));
        }
        let mut dict: Vec<String> = Vec::new();
        let mut dict_ix: HashMap<String, u32> = HashMap::new();
        let mut intern = |s: Option<&str>| -> u32 {
            match s {
                None => NONE,
                Some(s) => {
                    if let Some(&i) = dict_ix.get(s) {
                        return i;
                    }
                    let i = dict.len() as u32;
                    dict.push(s.to_string());
                    dict_ix.insert(s.to_string(), i);
                    i
                }
            }
        };
        let empty = HashMap::new();
        let look = |t: &str, k: Option<&String>| -> Option<String> {
            k.and_then(|k| self.lookups.get(t).unwrap_or(&empty).get(k)).cloned()
        };
        // Longest extension first: ".tzx.zip" before ".zip".
        self.extensions.sort_by_key(|e| std::cmp::Reverse(e.0.len()));
        let format_of = |link: &str| -> Option<String> {
            let l = link.to_ascii_lowercase();
            self.extensions.iter().find(|(e, _)| l.ends_with(e.as_str())).map(|(_, t)| t.clone())
        };

        self.entries.sort_by_key(|e| e.0);
        self.entries.dedup_by_key(|e| e.0);
        let index: HashMap<u32, usize> = self.entries.iter().enumerate().map(|(i, e)| (e.0, i)).collect();
        let mut out: Vec<CEntry> = Vec::with_capacity(self.entries.len());
        for (id, title, machine, players, genre, avail, language) in &self.entries {
            out.push(CEntry {
                id: *id,
                title: title.clone(),
                machine: intern(look("machinetypes", machine.as_ref()).as_deref()),
                genre: intern(look("genretypes", genre.as_ref()).as_deref()),
                avail: intern(look("availabletypes", avail.as_ref()).as_deref()),
                language: intern(look("languages", language.as_ref()).as_deref()),
                players: *players,
                year: self.releases.get(&(*id, 0)).copied().unwrap_or(0),
                score: self.scores.get(id).map(|s| s.0).unwrap_or(0),
                votes: self.scores.get(id).map(|s| s.1).unwrap_or(0),
                is_mod: false,
                aliases: Vec::new(),
                publishers: Vec::new(),
                authors: Vec::new(),
                releases: Vec::new(),
                files: Vec::new(),
                controls: Vec::new(),
                features: Vec::new(),
                requires: Vec::new(),
                remarks: String::new(),
                known_errors: String::new(),
            });
        }
        let mut rel: Vec<(&(u32, u16), &u16)> = self.releases.iter().collect();
        rel.sort();
        for ((e, seq), year) in rel {
            if let Some(&i) = index.get(e) {
                out[i].releases.push(CRelease { seq: *seq, year: *year, publishers: Vec::new() });
            }
        }
        self.publishers.sort_by_key(|p| (p.0, p.1, p.3));
        for (e, seq, label, _) in &self.publishers {
            let Some(&i) = index.get(e) else { continue };
            let name = intern(self.labels.get(label).map(String::as_str));
            if *seq == 0 {
                out[i].publishers.push(name);
            }
            match out[i].releases.iter_mut().find(|r| r.seq == *seq) {
                Some(r) => r.publishers.push(name),
                None => out[i].releases.push(CRelease { seq: *seq, year: 0, publishers: vec![name] }),
            }
        }
        self.authors.sort_by_key(|a| (a.0, a.2));
        for (e, label, _) in &self.authors {
            if let Some(&i) = index.get(e) {
                out[i].authors.push(intern(self.labels.get(label).map(String::as_str)));
            }
        }
        self.aliases.sort();
        for (e, _, t) in &self.aliases {
            if let Some(&i) = index.get(e)
                && !out[i].aliases.contains(t)
                && *t != out[i].title
            {
                out[i].aliases.push(t.clone());
            }
        }
        self.members.sort();
        for (tag, e) in &self.members {
            let (Some(&i), Some((name, ty))) = (index.get(e), self.tags.get(tag)) else { continue };
            let n = intern(Some(name));
            match ty.as_str() {
                "Q" => out[i].controls.push(n),
                "F" => out[i].features.push(n),
                _ => {}
            }
        }
        for (e, ty, t) in &self.notes {
            let Some(&i) = index.get(e) else { continue };
            let target = match ty.as_str() {
                "R" => &mut out[i].remarks,
                "E" => &mut out[i].known_errors,
                _ => continue,
            };
            if !target.is_empty() {
                target.push_str("\n\n");
            }
            target.push_str(t);
        }
        for (e, orig, ty) in &self.relations {
            let Some(&i) = index.get(e) else { continue };
            match ty.as_str() {
                "h" => {
                    let t = index.get(orig).map(|&j| self.entries[j].1.clone());
                    let n = intern(t.as_deref());
                    if n != NONE && !out[i].requires.contains(&n) {
                        out[i].requires.push(n);
                    }
                }
                "m" => out[i].is_mod = true,
                _ => {}
            }
        }
        self.downloads.sort_by_key(|d| (d.entry, d.seq, d.id));
        for d in &self.downloads {
            let Some(&i) = index.get(&d.entry) else { continue };
            if d.link.is_empty() {
                continue;
            }
            out[i].files.push(CFile {
                seq: d.seq,
                size: d.size.unwrap_or(NONE),
                filetype: intern(look("filetypes", d.filetype.as_ref()).as_deref()),
                format: intern(format_of(&d.link).as_deref()),
                language: intern(look("languages", d.language.as_ref()).as_deref()),
                scheme: intern(look("schemetypes", d.scheme.as_ref()).as_deref()),
                origin: intern(look("sourcetypes", d.source.as_ref()).as_deref()),
                comments: d.comments.clone().unwrap_or_default(),
                link: d.link.clone(),
            });
        }
        let mut cat = Catalogue { info: CatalogueInfo::default(), dict, entries: out, keys: Vec::new(), by_title: Default::default() };
        let (n, a) = cat.counts();
        info.entries = n;
        info.available = a;
        cat.info = info;
        cat.build_keys();
        Ok(cat)
    }
}

/// Build a catalogue from a dump (the `.sql` text). `total` is its size
/// when known (for progress); `progress(phase, done, total)` returns false
/// to cancel.
pub fn build(
    dump: impl Read,
    total: u64,
    info: CatalogueInfo,
    progress: &dyn Fn(Phase, u64, u64) -> bool,
) -> Result<Catalogue, LibError> {
    let mut raw = Raw::default();
    let mut reader =
        DumpReader::new(|t| TABLES.contains(&t) || LOOKUPS.contains(&t));
    reader.read(dump, |r| raw.add(r), |done| progress(Phase::Read, done, total))?;
    if !progress(Phase::Index, 0, 1) {
        return Err(LibError::Cancelled);
    }
    raw.finish(info)
}

// ------------------------------------------------------------ zip

/// The `.sql` member of a ZXDB zip: its offset, sizes, method and date.
struct ZipMember {
    data_offset: u64,
    compressed: u64,
    size: u64,
    method: u16,
    date: Option<String>,
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn dos_date(d: u16) -> Option<String> {
    let (y, m, day) = (1980 + (d >> 9) as u32, ((d >> 5) & 15) as u32, (d & 31) as u32);
    ((1..=12).contains(&m) && (1..=31).contains(&day)).then(|| format!("{y:04}-{m:02}-{day:02}"))
}

fn bad_zip(why: &str) -> LibError {
    LibError::Parse(format!("the catalogue file is not a valid ZXDB zip: {why}"))
}

fn zip_member(f: &mut File) -> Result<ZipMember, LibError> {
    let io = |e: std::io::Error| LibError::Io(e.to_string());
    let len = f.seek(SeekFrom::End(0)).map_err(io)?;
    // End of central directory: in the last 64 KB + 22 bytes.
    let tail_len = len.min(65_557);
    let mut tail = vec![0u8; tail_len as usize];
    f.seek(SeekFrom::Start(len - tail_len)).map_err(io)?;
    f.read_exact(&mut tail).map_err(io)?;
    let eocd = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| tail[i..i + 4] == *b"PK\x05\x06")
        .ok_or_else(|| bad_zip("no end of central directory"))?;
    let count = le16(&tail, eocd + 10) as usize;
    let cd_size = le32(&tail, eocd + 12) as u64;
    let cd_off = le32(&tail, eocd + 16) as u64;
    if cd_off.saturating_add(cd_size) > len || cd_size > 16 << 20 {
        return Err(bad_zip("central directory out of range"));
    }
    let mut cd = vec![0u8; cd_size as usize];
    f.seek(SeekFrom::Start(cd_off)).map_err(io)?;
    f.read_exact(&mut cd).map_err(io)?;
    let mut p = 0usize;
    for _ in 0..count {
        if p + 46 > cd.len() || cd[p..p + 4] != *b"PK\x01\x02" {
            return Err(bad_zip("bad central directory"));
        }
        let method = le16(&cd, p + 10);
        let date = le16(&cd, p + 14);
        let compressed = le32(&cd, p + 20) as u64;
        let size = le32(&cd, p + 24) as u64;
        let (nl, xl, cl) = (le16(&cd, p + 28) as usize, le16(&cd, p + 30) as usize, le16(&cd, p + 32) as usize);
        let local = le32(&cd, p + 42) as u64;
        let name = cd.get(p + 46..p + 46 + nl).ok_or_else(|| bad_zip("bad name"))?;
        let name = String::from_utf8_lossy(name).to_ascii_lowercase();
        p += 46 + nl + xl + cl;
        if !name.ends_with(".sql") {
            continue;
        }
        if method != 0 && method != 8 {
            return Err(bad_zip(&format!("compression method {method} is not supported")));
        }
        if compressed == 0xFFFF_FFFF || size == 0xFFFF_FFFF {
            return Err(bad_zip("zip64 is not supported"));
        }
        let mut lh = [0u8; 30];
        f.seek(SeekFrom::Start(local)).map_err(io)?;
        f.read_exact(&mut lh).map_err(|_| bad_zip("bad local header"))?;
        if lh[..4] != *b"PK\x03\x04" {
            return Err(bad_zip("bad local header"));
        }
        let data_offset = local + 30 + le16(&lh, 26) as u64 + le16(&lh, 28) as u64;
        if data_offset.saturating_add(compressed) > len {
            return Err(bad_zip("truncated"));
        }
        return Ok(ZipMember { data_offset, compressed, size, method, date: dos_date(date) });
    }
    Err(bad_zip("no .sql file inside"))
}

/// Build the catalogue from a downloaded `ZXDB_mysql.sql.zip`.
pub fn build_from_zip(
    zip: &Path,
    etag: Option<String>,
    progress: &dyn Fn(Phase, u64, u64) -> bool,
) -> Result<Catalogue, LibError> {
    let mut f = File::open(zip).map_err(|e| LibError::Io(format!("{}: {e}", zip.display())))?;
    let source_size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let m = zip_member(&mut f)?;
    f.seek(SeekFrom::Start(m.data_offset)).map_err(|e| LibError::Io(e.to_string()))?;
    let raw = BufReader::with_capacity(1 << 16, f).take(m.compressed);
    let info = CatalogueInfo { dump_date: m.date, source_size, etag, ..CatalogueInfo::default() };
    let built = if m.method == 8 {
        build(flate2::bufread::DeflateDecoder::new(raw), m.size, info, progress)
    } else {
        build(raw, m.size, info, progress)
    };
    built.map_err(|e| match e {
        // A truncated or corrupt deflate stream shows up as a read error.
        LibError::Parse(m) if m.contains("reading the dump") => bad_zip(&m),
        e => e,
    })
}

// ------------------------------------------------------------ index file

struct Enc(Vec<u8>);

impl Enc {
    fn u(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.0.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.0.push(v as u8);
    }
    fn s(&mut self, s: &str) {
        self.u(s.len() as u64);
        self.0.extend_from_slice(s.as_bytes());
    }
    /// Dictionary index (NONE as 0, others +1).
    fn d(&mut self, i: u32) {
        self.u(if i == NONE { 0 } else { i as u64 + 1 });
    }
    fn ds(&mut self, v: &[u32]) {
        self.u(v.len() as u64);
        for &i in v {
            self.d(i);
        }
    }
    fn opt(&mut self, s: &Option<String>) {
        match s {
            None => self.u(0),
            Some(s) => {
                self.u(1);
                self.s(s);
            }
        }
    }
}

struct Dec<'a> {
    b: &'a [u8],
    p: usize,
    dict_len: u32,
}

fn corrupt() -> LibError {
    LibError::Parse("the catalogue index is damaged".into())
}

impl Dec<'_> {
    fn u(&mut self) -> Result<u64, LibError> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.b.get(self.p).ok_or_else(corrupt)?;
            self.p += 1;
            v |= ((b & 0x7F) as u64) << shift;
            if b < 0x80 {
                return Ok(v);
            }
        }
        Err(corrupt())
    }
    fn n<T: TryFrom<u64>>(&mut self) -> Result<T, LibError> {
        T::try_from(self.u()?).map_err(|_| corrupt())
    }
    fn len(&mut self) -> Result<usize, LibError> {
        let n = self.u()?;
        if n > (self.b.len() - self.p) as u64 {
            return Err(corrupt());
        }
        Ok(n as usize)
    }
    fn s(&mut self) -> Result<String, LibError> {
        let n = self.len()?;
        let s = std::str::from_utf8(&self.b[self.p..self.p + n]).map_err(|_| corrupt())?.to_string();
        self.p += n;
        Ok(s)
    }
    fn d(&mut self) -> Result<u32, LibError> {
        match self.u()? {
            0 => Ok(NONE),
            i if i <= self.dict_len as u64 => Ok(i as u32 - 1),
            _ => Err(corrupt()),
        }
    }
    fn ds(&mut self) -> Result<Vec<u32>, LibError> {
        let n = self.len()?;
        (0..n).map(|_| self.d()).collect()
    }
    fn opt(&mut self) -> Result<Option<String>, LibError> {
        Ok(if self.u()? == 0 { None } else { Some(self.s()?) })
    }
}

fn fnv1a(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl Catalogue {
    /// The index file's bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc(Vec::with_capacity(16 << 20));
        let i = &self.info;
        e.opt(&i.dump_date);
        e.u(i.source_size);
        e.opt(&i.etag);
        e.u(i.built);
        e.u(self.dict.len() as u64);
        for s in &self.dict {
            e.s(s);
        }
        e.u(self.entries.len() as u64);
        for x in &self.entries {
            e.u(x.id as u64);
            e.s(&x.title);
            for d in [x.machine, x.genre, x.avail, x.language] {
                e.d(d);
            }
            e.u(x.players as u64);
            e.u(x.year as u64);
            e.u(x.score as u64);
            e.u(x.votes as u64);
            e.u(x.is_mod as u64);
            e.u(x.aliases.len() as u64);
            for a in &x.aliases {
                e.s(a);
            }
            e.ds(&x.publishers);
            e.ds(&x.authors);
            e.u(x.releases.len() as u64);
            for r in &x.releases {
                e.u(r.seq as u64);
                e.u(r.year as u64);
                e.ds(&r.publishers);
            }
            e.u(x.files.len() as u64);
            for f in &x.files {
                e.u(f.seq as u64);
                e.s(&f.link);
                e.u(if f.size == NONE { 0 } else { f.size as u64 + 1 });
                for d in [f.filetype, f.format, f.language, f.scheme, f.origin] {
                    e.d(d);
                }
                e.s(&f.comments);
            }
            e.ds(&x.controls);
            e.ds(&x.features);
            e.ds(&x.requires);
            e.s(&x.remarks);
            e.s(&x.known_errors);
        }
        let payload = e.0;
        let mut out = Vec::with_capacity(payload.len() + 28);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&INDEX_VERSION.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        out.extend_from_slice(&fnv1a(&payload).to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }

    /// Read an index file's bytes. Fails on another version or damage.
    pub fn decode(b: &[u8]) -> Result<Catalogue, LibError> {
        if b.len() < 28 || &b[..8] != MAGIC {
            return Err(LibError::Parse("not a catalogue index".into()));
        }
        let version = u32::from_le_bytes(b[8..12].try_into().unwrap_or_default());
        if version != INDEX_VERSION {
            return Err(LibError::Parse(format!("catalogue index version {version}, expected {INDEX_VERSION}")));
        }
        let len = u64::from_le_bytes(b[12..20].try_into().unwrap_or_default());
        let sum = u64::from_le_bytes(b[20..28].try_into().unwrap_or_default());
        let payload = &b[28..];
        if payload.len() as u64 != len || fnv1a(payload) != sum {
            return Err(corrupt());
        }
        let mut d = Dec { b: payload, p: 0, dict_len: 0 };
        let mut info = CatalogueInfo {
            dump_date: d.opt()?,
            source_size: d.u()?,
            etag: d.opt()?,
            built: d.u()?,
            index_size: b.len() as u64,
            ..CatalogueInfo::default()
        };
        let n = d.len()?;
        let dict: Vec<String> = (0..n).map(|_| d.s()).collect::<Result<_, _>>()?;
        d.dict_len = dict.len() as u32;
        let n = d.len()?;
        let mut entries = Vec::with_capacity(n);
        for _ in 0..n {
            let id = d.n()?;
            let title = d.s()?;
            let (machine, genre, avail, language) = (d.d()?, d.d()?, d.d()?, d.d()?);
            let players = d.n()?;
            let year = d.n()?;
            let score = d.n()?;
            let votes = d.n()?;
            let is_mod = d.u()? != 0;
            let na = d.len()?;
            let aliases = (0..na).map(|_| d.s()).collect::<Result<_, _>>()?;
            let publishers = d.ds()?;
            let authors = d.ds()?;
            let nr = d.len()?;
            let mut releases = Vec::with_capacity(nr);
            for _ in 0..nr {
                releases.push(CRelease { seq: d.n()?, year: d.n()?, publishers: d.ds()? });
            }
            let nf = d.len()?;
            let mut files = Vec::with_capacity(nf);
            for _ in 0..nf {
                let seq = d.n()?;
                let link = d.s()?;
                let size = match d.u()? {
                    0 => NONE,
                    s => u32::try_from(s - 1).map_err(|_| corrupt())?,
                };
                let (filetype, format, language, scheme, origin) = (d.d()?, d.d()?, d.d()?, d.d()?, d.d()?);
                files.push(CFile { seq, link, size, filetype, format, language, scheme, origin, comments: d.s()? });
            }
            entries.push(CEntry {
                id,
                title,
                machine,
                genre,
                avail,
                language,
                players,
                year,
                score,
                votes,
                is_mod,
                aliases,
                publishers,
                authors,
                releases,
                files,
                controls: d.ds()?,
                features: d.ds()?,
                requires: d.ds()?,
                remarks: d.s()?,
                known_errors: d.s()?,
            });
        }
        if d.p != payload.len() || !entries.windows(2).all(|w| w[0].id < w[1].id) {
            return Err(corrupt());
        }
        let mut cat = Catalogue { info: CatalogueInfo::default(), dict, entries, keys: Vec::new(), by_title: Default::default() };
        let (n, a) = cat.counts();
        info.entries = n;
        info.available = a;
        cat.info = info;
        cat.build_keys();
        Ok(cat)
    }
}

/// The files of the local catalogue under a cache directory.
pub(crate) struct Paths {
    pub dir: PathBuf,
    pub zip: PathBuf,
    pub index: PathBuf,
}

impl Paths {
    pub fn new(cache_root: &Path) -> Paths {
        let dir = cache_root.join(DIR);
        Paths { zip: dir.join(ZIP_NAME), index: dir.join(INDEX_NAME), dir }
    }
}

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Is the published catalogue (its ETag and size) another one than ours?
pub(crate) fn compare(info: &CatalogueInfo, etag: Option<&str>, len: Option<u64>) -> CatalogueCheck {
    let newer = match (info.etag.as_deref(), etag) {
        (Some(a), Some(b)) => a.trim_start_matches("W/") != b.trim_start_matches("W/"),
        _ => len.is_some_and(|l| l != info.source_size),
    };
    if newer { CatalogueCheck::Newer { size: len } } else { CatalogueCheck::UpToDate }
}
