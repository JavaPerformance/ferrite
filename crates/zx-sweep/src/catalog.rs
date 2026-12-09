//! The collection: TOSEC names, non-game material, and one representative
//! file per title.
//!
//! A TOSEC name is `Title (flags) (year)(publisher)(flags...)[flags...].ext`,
//! e.g. `Out Run (1987)(U.S. Gold)(48K-128K)[a][SpeedLock 3].tzx`.
//!
//! **A title** is one work: the files of a collection directory with the
//! same title text, year and publisher. A `[re-release]` joins the work of
//! the same year, or the only work of that title. Its files are the
//! alternates (`[a]`, `[a2]`), hacks, cracks, trainers, translations, other
//! formats, machine versions, sides and parts.
//!
//! **The representative**, best first:
//! 1. a plain release (no `[a]`, `[b]`, `[h]`, `[m]`, `[t]`, `[cr]`, `[tr]`,
//!    `[f]`, `[o]`; info tags such as `[aka ...]` or a loader name are fine),
//!    then the mildest flag;
//! 2. the 48K version (untagged, 16K, 48K, 48K-128K) unless only a 128K
//!    one exists;
//! 3. a whole tape, then the first side or part;
//! 4. TZX, then TAP, CSW, Z80, SZX, SNA;
//! 5. the original release before a re-release; English or untagged
//!    language; the shorter name.
//!
//! **Skipped**: formats the sweep does not run (disks, .sp, .pok...),
//! machines Ferrite does not have (TS2068/TC2068 only), and non-game
//! material by its name: demos (`(demo)`, `(demo-playable)`...), magazines
//! (a publisher or title with "Magazine"), and utilities/demoscene by
//! title words.

use std::collections::BTreeMap;
use std::path::Path;

/// One file of the collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Relative to the collection root: "Out Run/Out Run (1987)...tzx".
    pub rel: String,
    pub dir: String,
    pub title: String,
    pub year: String,
    pub publisher: String,
    /// The (...) groups after the publisher (machine, side, language...),
    /// and before the year (`demo`).
    pub parens: Vec<String>,
    /// The [...] groups.
    pub brackets: Vec<String>,
    pub ext: String,
    pub size: u64,
}

/// Why a file is not swept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Skip {
    /// Not a tape or snapshot the sweep runs.
    Format,
    /// A machine Ferrite does not emulate (Timex 2068).
    Machine,
    /// A demo version of a game ("(demo)").
    GameDemo,
    /// A magazine.
    Magazine,
    /// A utility, or demoscene work, by its title.
    Utility,
}

impl Skip {
    pub fn id(self) -> &'static str {
        match self {
            Skip::Format => "format",
            Skip::Machine => "machine",
            Skip::GameDemo => "game-demo",
            Skip::Magazine => "magazine",
            Skip::Utility => "utility-or-demoscene",
        }
    }

    pub fn non_game(self) -> bool {
        matches!(self, Skip::GameDemo | Skip::Magazine | Skip::Utility)
    }
}

pub const FORMATS: &[&str] = &["tzx", "tap", "csw", "z80", "szx", "sna", "slt"];

fn is_year(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 4 && b[..4].iter().all(|c| c.is_ascii_digit() || *c == b'x') && b[..2].iter().all(|c| c.is_ascii_digit() || *c == b'x')
}

/// Parse a TOSEC file name (directory and size given).
pub fn parse(dir: &str, file: &str, size: u64) -> Entry {
    let (stem, ext) = file.rsplit_once('.').map_or((file, ""), |(s, e)| (s, e));
    let ext = ext.to_ascii_lowercase();
    let (title, rest) = match stem.find(" (") {
        Some(i) => (&stem[..i], &stem[i + 1..]),
        None => match stem.find(" [") {
            Some(i) => (&stem[..i], &stem[i + 1..]),
            None => (stem, ""),
        },
    };
    let mut parens = Vec::new();
    let mut brackets = Vec::new();
    let (mut year, mut publisher) = (String::new(), String::new());
    let mut chars = rest.char_indices().peekable();
    let mut after_year = false;
    while let Some((i, c)) = chars.next() {
        let close = match c {
            '(' => ')',
            '[' => ']',
            _ => continue,
        };
        // Nested brackets do not occur; find the closing one.
        let mut depth = 1;
        let mut end = rest.len();
        for (j, d) in chars.by_ref() {
            if d == c {
                depth += 1;
            } else if d == close {
                depth -= 1;
                if depth == 0 {
                    end = j;
                    break;
                }
            }
        }
        let inner = rest[i + 1..end].to_string();
        if close == ']' {
            brackets.push(inner);
        } else if year.is_empty() && is_year(&inner) {
            year = inner;
            after_year = true;
        } else if after_year && publisher.is_empty() {
            publisher = inner;
            after_year = false;
        } else {
            parens.push(inner);
        }
    }
    Entry {
        rel: format!("{dir}/{file}"),
        dir: dir.to_string(),
        title: title.trim().to_string(),
        year,
        publisher,
        parens,
        brackets,
        ext,
        size,
    }
}

fn has_word(hay: &str, words: &[&str]) -> bool {
    let low = hay.to_ascii_lowercase();
    let toks: Vec<&str> = low.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
    words.iter().any(|w| {
        let ws: Vec<&str> = w.split(' ').collect();
        toks.windows(ws.len()).any(|t| t == ws.as_slice())
    })
}

impl Entry {
    /// Why this file is skipped, if it is.
    pub fn skip(&self) -> Option<Skip> {
        if self.parens.iter().any(|p| p.starts_with("demo")) {
            return Some(Skip::GameDemo);
        }
        if has_word(&self.publisher, &["magazine"]) || has_word(&self.title, &["magazine", "diskmag", "disk mag"]) {
            return Some(Skip::Magazine);
        }
        if has_word(
            &self.title,
            &["utility", "utilities", "toolkit", "copier", "megademo", "demo", "intro", "musicdisk", "music disk", "demodisk"],
        ) {
            return Some(Skip::Utility);
        }
        if !FORMATS.contains(&self.ext.as_str()) {
            return Some(Skip::Format);
        }
        let timex2068 = self.parens.iter().any(|p| p.contains("2068"));
        let tc2048 = self.parens.iter().any(|p| p.contains("TC2048"));
        if timex2068 && !tc2048 {
            return Some(Skip::Machine);
        }
        None
    }

    fn flag(&self, prefix: &str) -> bool {
        self.brackets.iter().any(|b| {
            b == prefix
                || b.strip_prefix(prefix).is_some_and(|r| r.starts_with(' ') || r.chars().next().is_some_and(|c| c.is_ascii_digit()))
        })
    }

    pub fn rerelease(&self) -> bool {
        self.brackets.iter().any(|b| b == "re-release")
    }

    /// 0 for a plain release, else the mildest... worst dump flag.
    pub fn dump_rank(&self) -> u32 {
        let mut r = 0;
        for (p, v) in [("a", 1), ("f", 2), ("m", 3), ("cr", 4), ("t", 5), ("tr", 6), ("h", 7), ("o", 8), ("b", 9)] {
            if self.flag(p) {
                r = r.max(v);
            }
        }
        r
    }

    /// 0: a 16K/48K version (or untagged); 1: 128K-family only; 2: +2A/+3.
    pub fn machine_rank(&self) -> u32 {
        let mut r = 0;
        for p in &self.parens {
            let p = p.as_str();
            if p.contains("48K") || p.contains("16K") {
                return 0;
            }
            if p.contains("+3") || p.contains("+2A") {
                r = r.max(2);
            } else if p.contains("128K") || p.contains("+2") || p.contains("Pentagon") || p.contains("Scorpion") || p.contains("TC2048") {
                r = r.max(1);
            }
        }
        r
    }

    /// The side/part: 0 whole, 1 the first, 5 a later one.
    pub fn part_rank(&self) -> u32 {
        let mut r = 0;
        for p in &self.parens {
            let first = |s: &str| s.starts_with("Side A") || s.starts_with("Part 1 ") || s.starts_with("Tape 1 ") || s.starts_with("Disk 1 ");
            if p.starts_with("Side ") || p.starts_with("Part ") || p.starts_with("Tape ") || p.starts_with("Disk ") {
                let ok = first(p) && !p.contains("Side B");
                r = r.max(if ok { 1 } else { 5 });
            }
        }
        r
    }

    /// Another side or part than the first exists for this file's work.
    pub fn multi_part(&self) -> bool {
        self.part_rank() > 0
    }

    pub fn format_rank(&self) -> u32 {
        FORMATS.iter().position(|f| *f == self.ext).unwrap_or(9) as u32
    }

    fn language_rank(&self) -> u32 {
        // TOSEC languages are lower case two-letter groups, countries upper case.
        let langs: Vec<&String> = self.parens.iter().filter(|p| p.len() >= 2 && p.chars().all(|c| c.is_ascii_lowercase() || c == '-')).collect();
        let countries = self.parens.iter().any(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_uppercase()));
        if langs.iter().any(|l| l.split('-').any(|x| x == "en")) || (langs.is_empty() && !countries) { 0 } else { 1 }
    }

    /// The ranking key (lower is better).
    pub fn rank(&self) -> (u32, u32, u32, u32, u32, u32, usize, String) {
        (
            self.dump_rank(),
            self.machine_rank(),
            self.part_rank(),
            self.format_rank(),
            self.rerelease() as u32,
            self.language_rank(),
            self.rel.len(),
            self.rel.clone(),
        )
    }
}

/// A title without its version ("Air Apparent v1.1" -> "Air Apparent").
pub fn title_key(t: &str) -> String {
    // "Game - 48K" and "Game - 128K" (a machine in the title) are one title.
    let t = ["16K", "48K", "128K", "+3", "+2"]
        .iter()
        .find_map(|m| t.strip_suffix(m).and_then(|h| h.strip_suffix(" - ")))
        .unwrap_or(t);
    match t.rsplit_once(' ') {
        Some((head, v))
            if v.len() >= 2
                && (v.starts_with('v') || v.starts_with('V'))
                && v[1..].chars().next().is_some_and(|c| c.is_ascii_digit())
                && v[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '.') =>
        {
            head.to_string()
        }
        _ => t.to_string(),
    }
}

/// The year of a date ("2016-09-09" -> "2016").
fn year_key(y: &str) -> String {
    y.chars().take(4).collect()
}

/// A title and its chosen file.
#[derive(Clone, Debug)]
pub struct Work {
    /// "Out Run (1987)(U.S. Gold)".
    pub title: String,
    pub chosen: Entry,
    /// Files of the work the sweep could run (the chosen one included).
    pub files: usize,
}

/// The selection over a collection.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub works: Vec<Work>,
    /// Skipped files by reason.
    pub skipped: BTreeMap<Skip, usize>,
    /// Titles whose every file was skipped as non-game material, by reason.
    pub non_game_titles: BTreeMap<Skip, usize>,
    /// All files seen.
    pub files: usize,
    /// Directories seen.
    pub dirs: usize,
}

/// Group `entries` into works and choose a file for each.
pub fn select(entries: Vec<Entry>) -> Selection {
    let mut sel = Selection { files: entries.len(), ..Default::default() };
    let mut dirs = std::collections::BTreeSet::new();
    // (dir, title) -> files that can run, and non-game reasons seen.
    let mut groups: BTreeMap<(String, String), Vec<Entry>> = BTreeMap::new();
    let mut non_game: BTreeMap<(String, String), Skip> = BTreeMap::new();
    // Versions of one program ("Game v1.0", "Game v1.1") are one title.
    for e in entries {
        dirs.insert(e.dir.clone());
        match e.skip() {
            Some(s) => {
                *sel.skipped.entry(s).or_default() += 1;
                if s.non_game() {
                    non_game.entry((e.dir.clone(), e.title.clone())).or_insert(s);
                }
            }
            None => groups.entry((e.dir.clone(), title_key(&e.title))).or_default().push(e),
        }
    }
    sel.dirs = dirs.len();
    for (key, s) in &non_game {
        if !groups.contains_key(key) {
            *sel.non_game_titles.entry(*s).or_default() += 1;
        }
    }
    for ((_, title), files) in groups {
        // Works: originals by (year, publisher); re-releases join the one
        // of their year, or the only one.
        let mut works: BTreeMap<(String, String), Vec<Entry>> = BTreeMap::new();
        let mut rereleases = Vec::new();
        for e in files {
            if e.rerelease() {
                rereleases.push(e);
            } else {
                works.entry((year_key(&e.year), e.publisher.clone())).or_default().push(e);
            }
        }
        for e in rereleases {
            let same_year: Vec<(String, String)> = works.keys().filter(|(y, _)| *y == year_key(&e.year)).cloned().collect();
            let key = if same_year.len() == 1 {
                same_year[0].clone()
            } else if works.len() == 1 && works.keys().next().is_some_and(|(y, _)| *y <= year_key(&e.year)) {
                // (A re-release comes out in its original's year or later.)
                works.keys().next().unwrap().clone()
            } else {
                (year_key(&e.year), e.publisher.clone())
            };
            works.entry(key).or_default().push(e);
        }
        for ((year, publisher), mut files) in works {
            files.sort_by_key(|e| e.rank());
            let n = files.len();
            let chosen = files.swap_remove(0);
            sel.works.push(Work { title: format!("{title} ({year})({publisher})"), chosen, files: n });
        }
    }
    sel.works.sort_by(|a, b| a.chosen.rel.to_lowercase().cmp(&b.chosen.rel.to_lowercase()));
    sel
}

/// Read the collection (names and sizes only; nothing is opened).
pub fn scan(root: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    let mut dirs: Vec<_> = std::fs::read_dir(root)?.filter_map(Result::ok).collect();
    dirs.sort_by_key(|d| d.file_name());
    for d in dirs {
        let dname = d.file_name().to_string_lossy().to_string();
        let Ok(ft) = d.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        let mut files: Vec<_> = std::fs::read_dir(d.path())?.filter_map(Result::ok).collect();
        files.sort_by_key(|f| f.file_name());
        for f in files {
            let Ok(md) = f.metadata() else { continue };
            if md.is_file() {
                out.push(parse(&dname, &f.file_name().to_string_lossy(), md.len()));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str) -> Entry {
        parse("D", name, 1000)
    }

    #[test]
    fn parses_tosec_names() {
        let x = e("Out Run (1987)(U.S. Gold)(48K-128K)(Tape 1 of 2 Side A)[a][SpeedLock 4].tzx");
        assert_eq!(x.title, "Out Run");
        assert_eq!(x.year, "1987");
        assert_eq!(x.publisher, "U.S. Gold");
        assert_eq!(x.parens, vec!["48K-128K", "Tape 1 of 2 Side A"]);
        assert_eq!(x.brackets, vec!["a", "SpeedLock 4"]);
        assert_eq!(x.ext, "tzx");
        assert_eq!(x.dump_rank(), 1);
        assert_eq!(x.part_rank(), 1);
        let d = e("19 Part 1 - Boot Camp (demo) (1988)(Cascade Games)(48K-128K)[Sinclair User Covertape].z80");
        assert_eq!(d.title, "19 Part 1 - Boot Camp");
        assert_eq!(d.year, "1988");
        assert_eq!(d.skip(), Some(Skip::GameDemo));
        assert_eq!(e("Advent (1985)(16-48 Tape Magazine).tap").skip(), Some(Skip::Magazine));
        assert_eq!(e("Chess (1983)(Timex)(TC2068-TS2068).tap").skip(), Some(Skip::Machine));
        assert_eq!(e("Chess (1983)(Timex)(TC2048-TS2068).tap").skip(), None);
        assert_eq!(e("Level (1995)(Example).SLT").skip(), None);
        assert_eq!(e("Jet Set Willy (1984)(Software Projects).scl").skip(), Some(Skip::Format));
        assert_eq!(e("Atic Atac (1983)(Ultimate)[h Somebody].tap").dump_rank(), 7);
        assert_eq!(e("Atic Atac (1983)(Ultimate)[aka Atic].tap").dump_rank(), 0);
        assert_eq!(e("Atic Atac (19xx)(Ultimate).tap").year, "19xx");
    }

    #[test]
    fn chooses_one_file_per_title() {
        let names = [
            "Chase H.Q. (1989)(Erbe)(+3)(ES)(en)[re-release].dsk",
            "Chase H.Q. (1989)(Erbe)(48K-128K)(ES)(en)(Side A)[re-release].tzx",
            "Chase H.Q. (1989)(Erbe)(48K-128K)(ES)(en)(Side B)[re-release].tzx",
            "Chase H.Q. (1989)(IBSA)(48K-128K)(ES)(en)(Side A)[re-release].tzx",
            "Chase H.Q. (1989)(Ocean)(128K).z80",
            "Chase H.Q. (1989)(Ocean)(128K)[a2].z80",
            "Chase H.Q. (1989)(Ocean)(128K)[h Saposoftware].tap",
        ];
        let s = select(names.iter().map(|n| parse("Chase H.Q", n, 1)).collect());
        assert_eq!(s.works.len(), 1, "{:?}", s.works);
        assert!(s.works[0].chosen.rel.contains("(Erbe)(48K-128K)(ES)(en)(Side A)"), "{}", s.works[0].chosen.rel);
        let names = [
            "Super Monaco GP (1991)(Kixx)(48K-128K)[re-release].tzx",
            "Super Monaco GP (1991)(U.S. Gold)(128K)[aka Super Monaco Grand Prix].z80",
            "Super Monaco GP (1991)(U.S. Gold)(48K-128K)[aka Super Monaco Grand Prix].tap",
            "Super Monaco GP (1991)(U.S. Gold)(48K-128K)[aka Super Monaco Grand Prix].tzx",
            "Super Monaco GP (1991)(U.S. Gold)(48K-128K)[a][aka Super Monaco Grand Prix].tzx",
        ];
        let s = select(names.iter().map(|n| parse("Super Monaco GP", n, 1)).collect());
        assert_eq!(s.works.len(), 1);
        assert_eq!(s.works[0].chosen.rel, format!("Super Monaco GP/{}", names[3]));
        // Different games of the same name stay apart.
        let names = ["Chess (1982)(Over the Spectrum)(16K).tzx", "Chess (1983)(Melbourne House)(16K)[m tzxtools].tap"];
        assert_eq!(select(names.iter().map(|n| parse("Chess", n, 1)).collect()).works.len(), 2);
        // The 128K version only when there is no 48K one.
        let names = ["Game (1990)(X)(128K).tzx", "Game (1990)(X).z80"];
        let s = select(names.iter().map(|n| parse("Game", n, 1)).collect());
        assert!(s.works[0].chosen.rel.ends_with(".z80"));
        // Versions are one title.
        let names = ["Air Apparent (2016)(Nichol, Stephen).tap", "Air Apparent v1.1 (2016-09-09)(Nichol, Stephen).tap"];
        assert_eq!(select(names.iter().map(|n| parse("Air Apparent", n, 1)).collect()).works.len(), 1);
        assert_eq!(title_key("Chatarrero 3 - 48K"), "Chatarrero 3");
        assert_eq!(title_key("Game v1.2b"), "Game");
        assert_eq!(title_key("Valley 2"), "Valley 2");
    }
}
