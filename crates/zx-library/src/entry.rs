//! The data the UI shows, parsed from ZXInfo API responses.

use serde_json::Value;

use crate::LibError;

/// Spectrum Computing's page for an entry (ids are shown without the
/// leading zeros there).
pub fn web_page(id: &str) -> String {
    let n = id.trim_start_matches('0');
    format!("https://spectrumcomputing.co.uk/entry/{}", if n.is_empty() { "0" } else { n })
}

/// ZXDB's availability of an entry. Only `Available` may be downloaded.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Availability {
    /// Distribution permitted.
    Available,
    /// "Distribution denied" by the copyright holder.
    DistributionDenied,
    /// "Distribution denied - still for sale".
    DeniedStillForSale,
    /// "Never released".
    NeverReleased,
    /// "Never released - recovered".
    NeverReleasedRecovered,
    /// "MIA": missing in action, no copy known.
    MissingInAction,
    /// "Not archived (available elsewhere)".
    NotArchived,
    /// "** DUPLICATED **": the entry duplicates another one.
    Duplicated,
    /// Missing (empty) or a value this crate does not know. Never downloadable.
    Unknown(String),
}

impl Availability {
    pub fn parse(s: Option<&str>) -> Availability {
        let s = s.unwrap_or("").trim();
        match s {
            "Available" => Availability::Available,
            "Distribution denied" => Availability::DistributionDenied,
            "Distribution denied - still for sale" => Availability::DeniedStillForSale,
            "Never released" => Availability::NeverReleased,
            "Never released - recovered" => Availability::NeverReleasedRecovered,
            "MIA" | "Missing in action" => Availability::MissingInAction,
            "Not archived (available elsewhere)" => Availability::NotArchived,
            "** DUPLICATED **" => Availability::Duplicated,
            other => Availability::Unknown(other.to_string()),
        }
    }

    /// The ZXDB wording.
    pub fn as_str(&self) -> &str {
        match self {
            Availability::Available => "Available",
            Availability::DistributionDenied => "Distribution denied",
            Availability::DeniedStillForSale => "Distribution denied - still for sale",
            Availability::NeverReleased => "Never released",
            Availability::NeverReleasedRecovered => "Never released - recovered",
            Availability::MissingInAction => "Missing in action",
            Availability::NotArchived => "Not archived (available elsewhere)",
            Availability::Duplicated => "Duplicated entry",
            Availability::Unknown(s) => s,
        }
    }

    /// Distribution of the files is permitted.
    pub fn is_distributable(&self) -> bool {
        *self == Availability::Available
    }

    /// Why the files cannot be downloaded (None when they can).
    pub fn refusal_reason(&self) -> Option<String> {
        Some(
            match self {
                Availability::Available => return None,
                Availability::DistributionDenied => "Distribution denied by the copyright holder",
                Availability::DeniedStillForSale => "Distribution denied: the copyright holder still sells this title",
                Availability::NeverReleased => "Never released: there are no files to download",
                Availability::NeverReleasedRecovered => {
                    "Never released (a recovered copy exists, but its distribution is not permitted)"
                }
                Availability::MissingInAction => "Missing in action: no copy of this title has been found",
                Availability::NotArchived => "Not archived by ZXDB: the title is available elsewhere",
                Availability::Duplicated => "Duplicate entry: see the original entry",
                Availability::Unknown(s) if s.is_empty() => "No distribution permission is recorded for this entry",
                Availability::Unknown(s) => {
                    return Some(format!("Distribution status \"{s}\" does not permit downloading"));
                }
            }
            .to_string(),
        )
    }
}

/// What a file is, from its ZXDB type and format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// TZX, TAP, PZX, CSW, WAV.
    Tape,
    /// +3 disk image (DSK).
    Plus3Disk,
    /// TR-DOS (Beta Disk) image: TRD, SCL.
    TrDosDisk,
    /// Z80, SNA, SZX.
    Snapshot,
    /// Interface 2 cartridge ROM.
    Cartridge,
    /// Microdrive cartridge (MDR): needs Interface 1.
    Microdrive,
    /// Timex DOCK cartridge and other machine-specific formats.
    OtherMachine,
    /// A POKEs file (.pok).
    Pokes,
    /// Instructions (text, HTML, PDF, scans).
    Instructions,
    /// Loading or in-game screen.
    Screen,
    /// Cover art: an inlay scan (front, back, side) or a cartridge box scan.
    Inlay,
    /// Map, advert, other pictures.
    Picture,
    /// Music rips (AY, MP3...).
    Music,
    /// RZX recording.
    Recording,
    Other,
}

impl FileKind {
    /// The emulator can load it and play: tapes, +3 disks, snapshots,
    /// Interface 2 cartridges, and TR-DOS disks (for the Beta Disk).
    pub fn is_program(self) -> bool {
        matches!(
            self,
            FileKind::Tape | FileKind::Plus3Disk | FileKind::TrDosDisk | FileKind::Snapshot | FileKind::Cartridge
        )
    }

    pub(crate) fn classify(type_name: &str, format: &str, path: &str) -> FileKind {
        let t = type_name.to_ascii_lowercase();
        let f = format.to_ascii_lowercase();
        let ext = inner_extension(path);
        if t.contains("pok") || f.contains("(pok)") || ext == "pok" {
            return FileKind::Pokes;
        }
        if t.contains("instructions") {
            return FileKind::Instructions;
        }
        // Before the cartridge rule: "ZX Interface 2 cartridge box scan".
        if t.starts_with("inlay") || t.contains("cartridge box scan") {
            return FileKind::Inlay;
        }
        if t == "loading screen" || t == "running screen" || (t.contains("screen") && f.contains("(scr)")) {
            return FileKind::Screen;
        }
        if t.contains("rzx") || f.contains("(rzx)") || ext == "rzx" {
            return FileKind::Recording;
        }
        if t.contains("music") || f.starts_with("music") {
            return FileKind::Music;
        }
        if f.contains("(mdr)") || ext == "mdr" {
            return FileKind::Microdrive;
        }
        if f.contains("(trd)") || f.contains("(scl)") || f.contains("tr-dos") || ext == "trd" || ext == "scl" {
            return FileKind::TrDosDisk;
        }
        if f.contains("(dsk)") || ext == "dsk" {
            return FileKind::Plus3Disk;
        }
        if f.contains("(dck)") || ext == "dck" || t.contains("dock") {
            return FileKind::OtherMachine;
        }
        if t.contains("interface 2") || f.contains("(rom)") || ext == "rom" {
            return FileKind::Cartridge;
        }
        if t.contains("snapshot") || ["z80", "sna", "szx", "slt"].contains(&ext.as_str()) {
            return FileKind::Snapshot;
        }
        if t.contains("tape") || ["tzx", "tap", "pzx", "csw", "wav"].contains(&ext.as_str()) {
            return FileKind::Tape;
        }
        if f.starts_with("picture") || t.contains("map") || t.contains("advert") {
            return FileKind::Picture;
        }
        FileKind::Other
    }
}

/// The extension of a file, looking inside ".zip": "x.tzx.zip" -> "tzx".
pub(crate) fn inner_extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let name = name.strip_suffix(".zip").unwrap_or(&name);
    name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default()
}

/// A downloadable file: a release's game file or an additional download.
#[derive(Clone, Debug, PartialEq)]
pub struct GameFile {
    /// Path on the ZXDB mirrors ("/pub/sinclair/games/h/X.tzx.zip"), or a
    /// full URL for files hosted elsewhere (never downloaded).
    pub path: String,
    pub size: Option<u64>,
    pub kind: FileKind,
    /// ZXDB type: "Tape image", "Disk image", "POK pokes file", "Instructions"...
    pub type_name: String,
    /// ZXDB format: "Perfect tape (TZX)", "Tape (TAP)", "+3 disk (DSK)"...
    pub format: String,
    /// "Original release (O)", "Re-release (R)", ...
    pub origin: Option<String>,
    pub comments: Option<String>,
    /// Loader / protection, e.g. "SpeedLock 7".
    pub encoding: Option<String>,
    pub language: Option<String>,
    /// The release it belongs to (0 = original release); None for
    /// additional downloads.
    pub release: Option<u32>,
    /// That release's (first) publisher.
    pub publisher: Option<String>,
}

impl GameFile {
    /// The last path component, e.g. "HoraceGoesToTheTower.tzx.zip" (what
    /// to pass to `Machine::load_file` as the name).
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// Extension of the file inside the zip ("tzx", "dsk", "pok"...).
    pub fn extension(&self) -> String {
        inner_extension(&self.path)
    }
}

/// Loading screen or in-game screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScreenKind {
    Loading,
    Running,
}

/// A screen of an entry: the .scr dump and/or a picture of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub kind: ScreenKind,
    /// 6912-byte screen dump on the mirrors.
    pub scr_path: Option<String>,
    /// PNG / GIF picture (on the mirrors, /zxscreens/... on zxinfo.dk).
    pub image_path: Option<String>,
}

/// Which side of the box a cover scan shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoverSide {
    Front,
    Back,
    /// The spine.
    Side,
    /// A box scan of another kind (Interface 2 cartridge boxes).
    Other,
}

/// A cover scan of an entry: an image file on the ZXDB mirrors.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub side: CoverSide,
    /// Path on the mirrors ("/pub/sinclair/games-inlays/...jpg").
    pub path: String,
    /// From the file name: JPEG, GIF or PNG.
    pub format: ImageFormat,
}

/// The cover scans among an entry's additional downloads (pictures only:
/// PDF scans are left out), front first.
pub(crate) fn covers_of(files: &[GameFile]) -> Vec<Cover> {
    let mut out: Vec<Cover> = files
        .iter()
        .filter(|f| f.kind == FileKind::Inlay)
        .filter_map(|f| {
            let format = ImageFormat::from_name(&f.path);
            if !matches!(format, ImageFormat::Png | ImageFormat::Gif | ImageFormat::Jpeg) {
                return None;
            }
            let side = match f.type_name.as_str() {
                "Inlay - Front" => CoverSide::Front,
                "Inlay - Back" => CoverSide::Back,
                "Inlay - Side" => CoverSide::Side,
                _ => CoverSide::Other,
            };
            Some(Cover { side, path: f.path.clone(), format })
        })
        .collect();
    let rank = |s: CoverSide| match s {
        CoverSide::Front => 0,
        CoverSide::Other => 1,
        CoverSide::Back => 2,
        CoverSide::Side => 3,
    };
    out.sort_by_key(|c| rank(c.side));
    out
}

/// Format of the bytes returned by `Library::screen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    /// Spectrum screen memory dump: 6144 bytes bitmap + 768 attributes
    /// (some dumps carry extra bytes, e.g. a ULAplus palette).
    Scr,
    Png,
    Gif,
    Jpeg,
    Other,
}

impl ImageFormat {
    /// The format a file name says (".jpg", ".png", ".gif", ".scr").
    pub fn from_name(path: &str) -> ImageFormat {
        match inner_extension(path).as_str() {
            "png" => ImageFormat::Png,
            "gif" => ImageFormat::Gif,
            "jpg" | "jpeg" => ImageFormat::Jpeg,
            "scr" => ImageFormat::Scr,
            _ => ImageFormat::Other,
        }
    }

    pub(crate) fn detect(path: &str, bytes: &[u8]) -> ImageFormat {
        if bytes.starts_with(b"\x89PNG") {
            ImageFormat::Png
        } else if bytes.starts_with(b"GIF8") {
            ImageFormat::Gif
        } else if bytes.starts_with(&[0xFF, 0xD8]) {
            ImageFormat::Jpeg
        } else if inner_extension(path) == "scr" && bytes.len() >= 6912 {
            ImageFormat::Scr
        } else {
            ImageFormat::Other
        }
    }
}

/// A full ZXDB entry (from `Library::details`).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Seven digits, e.g. "0026600".
    pub id: String,
    pub title: String,
    pub year: Option<u16>,
    pub publishers: Vec<String>,
    pub authors: Vec<String>,
    /// "Arcade Game: Platform".
    pub genre: Option<String>,
    /// "Arcade Game".
    pub genre_type: Option<String>,
    /// "Platform".
    pub genre_subtype: Option<String>,
    /// "ZX-Spectrum 48K", "ZX-Spectrum 128K", "ZX-Spectrum 128 +3", ...
    pub machine_type: Option<String>,
    pub availability: Availability,
    /// Average vote (1-10) on Spectrum Computing and number of votes.
    pub score: Option<f32>,
    pub votes: Option<u32>,
    /// "Kempston Joystick", "Interface 2 (right)", "Cursor", "Redefineable keys"...
    pub controls: Vec<String>,
    /// Titles of the hardware entries the program requires ("Kempston Mouse"...).
    pub requires_hardware: Vec<String>,
    /// ZXDB features ("AY Sound", "Lenslok Protection", "ULAplus Support"...).
    pub features: Vec<String>,
    pub players: Option<u32>,
    pub language: Option<String>,
    /// "SOFTWARE", "HARDWARE", "BOOK".
    pub content_type: Option<String>,
    /// Notes, with ZXDB's {Title|Publisher|id} links reduced to the title.
    pub remarks: Option<String>,
    pub known_errors: Option<String>,
    /// Files of every release, in ZXDB order.
    pub files: Vec<GameFile>,
    pub screens: Vec<Screen>,
    /// Instructions, POKEs, maps, inlays, screens, music...
    pub additional: Vec<GameFile>,
    /// Cover scans (inlays), front first; from `additional`.
    pub covers: Vec<Cover>,
    /// https://spectrumcomputing.co.uk/entry/<id>
    pub web_page: String,
}

impl Entry {
    /// Parse a `/v3/games/<id>?mode=full` response.
    pub fn from_json(json: &str) -> Result<Entry, LibError> {
        let v: Value = serde_json::from_str(json).map_err(|e| LibError::Parse(e.to_string()))?;
        Entry::from_value(&v)
    }

    pub(crate) fn from_value(v: &Value) -> Result<Entry, LibError> {
        if v.get("found").and_then(Value::as_bool) == Some(false) {
            return Err(LibError::NotFound(format!("entry {}", text(v, "_id").unwrap_or_default())));
        }
        let id = text(v, "_id").ok_or_else(|| LibError::Parse("record without _id".into()))?;
        let s = v.get("_source").ok_or_else(|| LibError::Parse(format!("record {id} without _source")))?;
        let (score, votes) = score(s);
        let mut files = Vec::new();
        for r in array(s, "releases") {
            let seq = number(r, "releaseSeq").map(|n| n as u32);
            let publisher = array(r, "publishers").iter().find_map(|p| text(p, "name"));
            for f in array(r, "files") {
                if let Some(mut gf) = game_file(f) {
                    gf.release = seq;
                    gf.publisher = publisher.clone();
                    files.push(gf);
                }
            }
        }
        let additional: Vec<GameFile> = array(s, "additionalDownloads").iter().filter_map(game_file).collect();
        Ok(Entry {
            web_page: web_page(&id),
            title: text(s, "title").unwrap_or_default(),
            year: number(s, "originalYearOfRelease").map(|y| y as u16),
            publishers: names(s, "publishers", "name"),
            authors: names(s, "authors", "name"),
            genre: text(s, "genre"),
            genre_type: text(s, "genreType"),
            genre_subtype: text(s, "genreSubType"),
            machine_type: text(s, "machineType"),
            availability: Availability::parse(text(s, "availability").as_deref()),
            score,
            votes,
            controls: names(s, "controls", "control"),
            requires_hardware: names(s, "requiresHardware", "title"),
            features: names(s, "features", "name"),
            players: number(s, "numberOfPlayers").map(|n| n as u32),
            language: text(s, "language"),
            content_type: text(s, "contentType"),
            remarks: text(s, "remarks").map(|r| strip_links(&r)),
            known_errors: text(s, "knownErrors").map(|r| strip_links(&r)),
            screens: screens(s),
            covers: covers_of(&additional),
            files,
            additional,
            id,
        })
    }

    /// The files may be downloaded (ZXDB availability "Available").
    pub fn is_distributable(&self) -> bool {
        self.availability.is_distributable()
    }

    /// Why the files cannot be downloaded (None when they can).
    pub fn download_refusal(&self) -> Option<String> {
        self.availability.refusal_reason()
    }
}

/// One search hit (the "tiny" record: enough for a result list).
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub year: Option<u16>,
    pub publishers: Vec<String>,
    pub genre: Option<String>,
    pub machine_type: Option<String>,
    pub availability: Availability,
    pub score: Option<f32>,
    pub votes: Option<u32>,
    pub screens: Vec<Screen>,
    /// Cover scans, front first (the local catalogue has them; ZXInfo
    /// search hits do not).
    pub covers: Vec<Cover>,
    pub web_page: String,
}

impl Summary {
    pub fn is_distributable(&self) -> bool {
        self.availability.is_distributable()
    }
}

/// A page of search results.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchPage {
    /// Number of matching entries.
    pub total: u64,
    /// 0-based page number and page size of this page.
    pub page: u32,
    pub page_size: u32,
    pub hits: Vec<Summary>,
}

impl SearchPage {
    /// Parse a `/v3/search` response.
    pub fn from_json(json: &str, page: u32, page_size: u32) -> Result<SearchPage, LibError> {
        let v: Value = serde_json::from_str(json).map_err(|e| LibError::Parse(e.to_string()))?;
        let hits = v.get("hits").ok_or_else(|| LibError::Parse("search response without hits".into()))?;
        let total = match hits.get("total") {
            Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
            Some(t) => t.get("value").and_then(Value::as_u64).unwrap_or(0),
            None => 0,
        };
        let hits = array(hits, "hits").iter().filter_map(summary).collect();
        Ok(SearchPage { total, page, page_size, hits })
    }

    pub fn page_count(&self) -> u32 {
        if self.page_size == 0 { 0 } else { self.total.div_ceil(self.page_size as u64).min(u32::MAX as u64) as u32 }
    }

    pub fn has_more(&self) -> bool {
        (self.page as u64 + 1) * (self.page_size as u64) < self.total
    }
}

pub(crate) fn summary(h: &Value) -> Option<Summary> {
    let id = text(h, "_id")?;
    let s = h.get("_source")?;
    let (score, votes) = score(s);
    Some(Summary {
        web_page: web_page(&id),
        title: text(s, "title").unwrap_or_default(),
        year: number(s, "originalYearOfRelease").map(|y| y as u16),
        publishers: names(s, "publishers", "name"),
        genre: text(s, "genre"),
        machine_type: text(s, "machineType"),
        availability: Availability::parse(text(s, "availability").as_deref()),
        score,
        votes,
        screens: screens(s),
        covers: Vec::new(),
        id,
    })
}

// ------------------------------------------------------------ JSON helpers

fn array<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

/// A non-empty string field (numbers are accepted and formatted).
fn text(v: &Value, key: &str) -> Option<String> {
    match v.get(key)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A number field, also accepting numeric strings ("release_seq": "0").
fn number(v: &Value, key: &str) -> Option<u64> {
    match v.get(key)? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn names(v: &Value, key: &str, field: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in array(v, key) {
        if let Some(n) = text(x, field)
            && !out.contains(&n)
        {
            out.push(n);
        }
    }
    out
}

fn score(s: &Value) -> (Option<f32>, Option<u32>) {
    let sc = s.get("score");
    let score = sc.and_then(|x| x.get("score")).and_then(Value::as_f64).map(|x| x as f32);
    let votes = sc.and_then(|x| x.get("votes")).and_then(Value::as_u64).map(|x| x as u32);
    (score, votes)
}

fn game_file(f: &Value) -> Option<GameFile> {
    let path = text(f, "path")?;
    let type_name = text(f, "type").unwrap_or_default();
    let format = text(f, "format").unwrap_or_default();
    Some(GameFile {
        kind: FileKind::classify(&type_name, &format, &path),
        size: number(f, "size"),
        origin: text(f, "origin"),
        comments: text(f, "comments"),
        encoding: text(f, "encodingScheme").filter(|e| e != "None" && e != "Undetermined"),
        language: text(f, "language"),
        release: None,
        publisher: None,
        path,
        type_name,
        format,
    })
}

fn screens(s: &Value) -> Vec<Screen> {
    let mut out: Vec<Screen> = Vec::new();
    for x in array(s, "screens") {
        let kind = match text(x, "type").as_deref() {
            Some("Loading screen") => ScreenKind::Loading,
            Some("Running screen") => ScreenKind::Running,
            _ => continue,
        };
        let scr_path = text(x, "scrUrl");
        let url = text(x, "url");
        let (scr_path, image_path) = match url {
            Some(u) if inner_extension(&u) == "scr" => (scr_path.or(Some(u)), None),
            u => (scr_path, u),
        };
        out.push(Screen { kind, scr_path, image_path });
    }
    // Screens only listed as additional downloads.
    for f in array(s, "additionalDownloads").iter().filter_map(game_file) {
        let kind = match f.type_name.as_str() {
            "Loading screen" => ScreenKind::Loading,
            "Running screen" => ScreenKind::Running,
            _ => continue,
        };
        let known =
            out.iter().any(|x| x.scr_path.as_deref() == Some(&f.path) || x.image_path.as_deref() == Some(&f.path));
        if known {
            continue;
        }
        let screen = if f.extension() == "scr" {
            Screen { kind, scr_path: Some(f.path), image_path: None }
        } else {
            Screen { kind, scr_path: None, image_path: Some(f.path) }
        };
        out.push(screen);
    }
    out
}

/// ZXDB marks links to other entries as {Title|Publisher|id}: keep the title.
pub(crate) fn strip_links(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) if after[..close].contains('|') => {
                out.push_str(after[..close].split('|').next().unwrap_or(""));
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zxdb_links_are_reduced_to_titles() {
        assert_eq!(
            strip_links("Driver for the {Kempston Mouse|Kempston Micro Electronics Ltd|1000221}. Later shipped."),
            "Driver for the Kempston Mouse. Later shipped."
        );
        assert_eq!(strip_links("a {b} c {d|e"), "a {b} c {d|e");
        assert_eq!(web_page("0000001"), "https://spectrumcomputing.co.uk/entry/1");
        assert_eq!(inner_extension("/pub/x/Game.Name.tzx.zip"), "tzx");
        assert_eq!(inner_extension("/pub/x/Game.pok"), "pok");
    }
}
