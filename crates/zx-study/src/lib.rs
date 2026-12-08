//! Learning from the masters (docs/studio/S7.md): a labelled,
//! reassemblable, costed study of a game, from a recorded session.
//!
//! 1. [`collect`]: the session (an S4 replay) is played back with the
//!    machine's access map on (read, write, execute per address).
//! 2. [`analyse`] (S7a): code and data separated, labels.
//! 3. [`idioms`] and [`notes`] (S7b): idiom comments, and the user's
//!    names and comments in a side file a re-analysis keeps.
//! 4. [`listing`] and [`verify`] (S7c): the listing, reassembled with
//!    z80-asm and compared byte for byte with the memory image.
//! 5. [`hot`] (S7d): the profiler's top routines.
//! 6. [`cheat`] (S7e): counters that change on events, POKEs proved by
//!    replay, a `.pok` file.
//!
//! **Local analysis only.** A study is written to the user's data folder
//! (the caller chooses it: `studies/` there); nothing here uploads,
//! bundles or shares it. The user is responsible for owning what they
//! study.

pub mod analyse;
pub mod cheat;
pub mod collect;
pub mod hot;
pub mod idioms;
pub mod listing;
pub mod names;
pub mod notes;
pub mod record;
pub mod verify;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::analyse::{Analysis, Class, LabelKind};
use crate::cheat::Candidate;
use crate::collect::Collected;
use crate::hot::HotRoutine;
use crate::idioms::Idiom;
use crate::listing::Listing;
use crate::notes::Notes;
use crate::verify::Proof;

/// Said in every listing's header, the docs and the panel.
pub const OWNERSHIP: &str = "For your own study of a program you own. You are responsible for owning it. Studies stay on this machine: Ferrite never uploads, bundles or shares them.";

/// What to do.
#[derive(Clone, Debug)]
pub struct Settings {
    pub collect: collect::Settings,
    /// Prove lives candidates by replay (how many to try).
    pub prove: usize,
    /// Hot routines kept.
    pub hot: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { collect: collect::Settings { profile: true, ..Default::default() }, prove: 3, hot: 12 }
    }
}

/// Counts for people and tools (`study.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub name: String,
    pub model: String,
    pub session_frames: u64,
    pub start_frame: u64,
    pub frames: u64,
    pub seconds: f64,
    pub split: analyse::Split,
    /// Labels by kind ("sub" → 120).
    pub labels: BTreeMap<String, u32>,
    pub rom_calls: Vec<String>,
    pub isr: Option<u16>,
    pub proof: Proof,
    pub idioms: BTreeMap<String, u32>,
    pub hot: Vec<HotRoutine>,
    pub cheats: Vec<Candidate>,
    pub renamed: u32,
    pub commented: u32,
    /// Host time: the replay, the rest of the analysis, the proofs (ms).
    pub replay_ms: u64,
    pub analysis_ms: u64,
    pub cheat_ms: u64,
}

/// A finished study.
pub struct Study {
    pub summary: Summary,
    pub collected: Collected,
    pub analysis: Analysis,
    pub idioms: Vec<Idiom>,
    pub listing: Listing,
    /// The listing's text (what is verified and saved).
    pub text: String,
    pub notes: Notes,
}

impl Study {
    /// The label name at `addr` (the user's, else the study's).
    pub fn name_at(&self, addr: u16) -> Option<String> {
        self.notes.label(addr).map(|s| s.to_string()).or_else(|| self.analysis.labels.get(&addr).map(|l| l.name.clone()))
    }

    /// "sub_8A3C" or "$8A3C".
    pub fn describe(&self, addr: u16) -> String {
        self.name_at(addr).unwrap_or_else(|| format!("${addr:04X}"))
    }

    /// The address of a label name.
    pub fn find_name(&self, name: &str) -> Option<u16> {
        self.notes.renames().into_iter().find(|(_, n)| n == name).map(|(a, _)| a).or_else(|| {
            self.analysis.labels.values().find(|l| l.name == name && self.notes.label(l.addr).is_none()).map(|l| l.addr)
        })
    }

    /// Rebuild the listing after the notes changed (no replay).
    pub fn relist(&mut self) {
        let (listing, text) = make_listing(&self.analysis, &self.collected, &self.idioms, &self.notes, &self.summary.name);
        self.listing = listing;
        self.text = text;
        self.summary.proof = verify::verify(&self.text, &self.collected.image);
        self.summary.renamed = self.notes.labels.len() as u32;
        self.summary.commented = self.notes.comments.len() as u32;
    }

    /// An instruction-level explanation of the routine at `addr`: its
    /// lines, idioms, what calls it, and its cost when profiled.
    pub fn explain(&self, addr: u16) -> String {
        let (lo, hi) = hot::routine_range(&self.analysis, addr);
        let mut s = format!("{} (${addr:04X}-${hi:04X})\n", self.describe(addr));
        let callers: Vec<String> = self
            .analysis
            .insts
            .iter()
            .filter(|i| i.target() == Some(addr))
            .take(12)
            .map(|i| format!("{} at ${:04X}", i.op(), i.addr))
            .collect();
        if !callers.is_empty() {
            s += &format!("Reached from: {}\n", callers.join(", "));
        }
        if let Some(h) = self.summary.hot.iter().find(|h| h.entry == addr) {
            s += &format!("Cost: {:.0} T-states a call with contention, {:.2} calls a frame, {:.1}% of the time\n", h.t_per_call, h.per_frame, h.share * 100.0);
            for w in &h.why {
                s += &format!("Why it is fast: {w}\n");
            }
        }
        for l in self.listing.lines.iter().filter(|l| l.addr >= lo && l.addr <= hi && l.kind != listing::LineKind::Note) {
            let lab = l.label.as_ref().map(|x| format!("{x}:")).unwrap_or_default();
            s += &format!("${:04X}  {lab:<14}{}", l.addr, l.text);
            if !l.comment.is_empty() {
                s += &format!("  ; {}", l.comment);
            }
            s.push('\n');
        }
        s
    }
}

/// Final names: the study's labels with the user's renames over them.
pub fn label_names(an: &Analysis, notes: &Notes) -> BTreeMap<u16, String> {
    let mut names: BTreeMap<u16, String> = an.labels.iter().map(|(a, l)| (*a, l.name.clone())).collect();
    for (a, n) in notes.renames() {
        if names.contains_key(&a) || an.at.contains_key(&a) || a < 0x4000 && an.rom_used.contains_key(&a) {
            names.insert(a, n);
        }
    }
    // ROM names live in the equs.
    names.retain(|a, _| *a >= 0x4000);
    names
}

fn make_listing(an: &Analysis, c: &Collected, idioms: &[Idiom], notes: &Notes, name: &str) -> (Listing, String) {
    let names = label_names(an, notes);
    let mut comments: HashMap<u16, String> = HashMap::new();
    for i in idioms {
        let e = comments.entry(i.addr).or_default();
        if !e.is_empty() {
            e.push_str("; ");
        }
        e.push_str(&i.comment);
    }
    for (a, t) in notes.comment_list() {
        let e = comments.entry(a).or_default();
        if !e.is_empty() {
            e.push_str("; ");
        }
        e.push_str(&t);
    }
    let header = header(name, c, an);
    let mut l = listing::build(an, &c.image, &names, &comments, name);
    // ROM renames go into the equs.
    for e in &mut l.equs {
        if let Some(n) = notes.label(e.1) {
            e.0 = n.to_string();
        }
    }
    l.settle(&c.image, &header);
    let (text, _) = l.render(&header);
    (l, text)
}

fn header(name: &str, c: &Collected, an: &Analysis) -> Vec<String> {
    vec![
        format!("Study of {name} ({}), from a recorded session: {:.1} s studied from frame {}.", c.model.name(), c.seconds(), c.start),
        OWNERSHIP.to_string(),
        format!(
            "Coverage: {:.1}% of RAM classified ({:.1}% without the screen). Code {} bytes, self-modifying {}, data {}, variables {}, buffers {}, unknown {}.",
            an.split.ram_pct, an.split.program_pct, an.split.code, an.split.smc, an.split.data, an.split.var, an.split.buffer, an.split.unknown
        ),
        "Reassemble with Ferrite's assembler (crates/z80-asm): the bytes equal the memory image at the end of the session.".to_string(),
    ]
}

/// Study a session (`.fzr` bytes).
pub fn study(session: &[u8], name: &str, notes: Notes, s: &Settings) -> Result<Study, String> {
    let c = collect::collect(session, &s.collect)?;
    let t1 = std::time::Instant::now();
    let an = analyse::analyse(&c);
    let idioms = idioms::find(&an.insts, an.isr);
    let (listing, text) = make_listing(&an, &c, &idioms, &notes, name);
    let proof = verify::verify(&text, &c.image);
    let mut labels: BTreeMap<String, u32> = BTreeMap::new();
    for l in an.labels.values() {
        let k = match l.kind {
            LabelKind::Sub => "sub",
            LabelKind::Isr => "isr",
            LabelKind::Loc => "loc",
            LabelKind::Code => "code",
            LabelKind::Smc => "smc",
            LabelKind::Table => "tbl",
            LabelKind::Var => "var",
            LabelKind::Buffer => "buf",
            LabelKind::SysVar => "sysvar",
            LabelKind::Rom => "rom",
        };
        *labels.entry(k.to_string()).or_default() += 1;
    }
    let mut idiom_counts: BTreeMap<String, u32> = BTreeMap::new();
    for i in &idioms {
        *idiom_counts.entry(i.kind.name().to_string()).or_default() += 1;
    }
    let names = label_names(&an, &notes);
    let hot = match &c.hot {
        Some(acc) => hot::hot_routines(acc, &an, &c.image, &|a| names.get(&a).cloned().unwrap_or_else(|| format!("${a:04X}")), s.hot),
        None => Vec::new(),
    };
    let analysis_ms = t1.elapsed().as_millis() as u64;
    let t2 = std::time::Instant::now();
    let mut cheats = cheat::find(&c, &an);
    if s.prove > 0 {
        cheat::prove(&c, &an, session, &mut cheats, s.prove);
    }
    let cheat_ms = t2.elapsed().as_millis() as u64;
    let summary = Summary {
        name: name.to_string(),
        model: c.model.name().to_string(),
        session_frames: c.start + c.frames,
        start_frame: c.start,
        frames: c.frames,
        seconds: c.seconds(),
        split: an.split.clone(),
        labels,
        rom_calls: an.rom_used.values().map(|s| s.to_string()).collect(),
        isr: an.isr,
        proof,
        idioms: idiom_counts,
        hot,
        cheats,
        renamed: notes.labels.len() as u32,
        commented: notes.comments.len() as u32,
        replay_ms: c.host_ms,
        analysis_ms,
        cheat_ms,
    };
    Ok(Study { summary, collected: c, analysis: an, idioms, listing, text, notes })
}

/// The folder name of a study: the name, made safe.
pub fn folder_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "study".into() } else { s }
}

/// Write a study's files into `dir`: `study.json` (the summary),
/// `listing.asm`, `verify.txt`, `cheats.pok`, `labels.json`, `lines.json`
/// (the listing's lines), `map.txt` (a class letter per address from
/// $4000), `image.bin` (the 64K memory image) and the
/// session (`session.fzr`). The side file (`notes.json`) is the user's
/// and only written when it changes.
pub fn save(st: &Study, session: &[u8], dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let w = |name: &str, data: &[u8]| std::fs::write(dir.join(name), data).map_err(|e| format!("{}: {e}", dir.join(name).display()));
    w("study.json", serde_json::to_string_pretty(&st.summary).map_err(|e| e.to_string())?.as_bytes())?;
    w("listing.asm", st.text.as_bytes())?;
    let p = &st.summary.proof;
    let mut v = format!("{}\n", p.summary());
    for d in &p.diffs {
        v += &format!("${:04X}: image ${:02X}, assembly {}\n", d.addr, d.want, d.got.map(|g| format!("${g:02X}")).unwrap_or("none".into()));
    }
    for e in &p.errors {
        v += &format!("{e}\n");
    }
    w("verify.txt", v.as_bytes())?;
    w("cheats.pok", cheat::pok_file(&st.summary.cheats).as_bytes())?;
    let labels: Vec<&analyse::Label> = st.analysis.labels.values().collect();
    w("labels.json", serde_json::to_string_pretty(&labels).map_err(|e| e.to_string())?.as_bytes())?;
    w("lines.json", serde_json::to_string(&st.listing).map_err(|e| e.to_string())?.as_bytes())?;
    let classes: String = (0x4000..0x10000usize)
        .map(|a| match st.analysis.class[a] {
            Class::Unknown => '.',
            Class::Code => 'c',
            Class::Smc => 's',
            Class::Data => 'd',
            Class::Var => 'v',
            Class::Buffer => 'b',
        })
        .collect();
    w("map.txt", classes.as_bytes())?;
    // The memory image the listing is proved against.
    w("image.bin", &st.collected.image)?;
    w("session.fzr", session)?;
    Ok(dir.to_path_buf())
}

/// A saved study, read back (for the panel and tools): its summary and
/// listing.
pub struct Saved {
    pub dir: PathBuf,
    pub summary: Summary,
    pub listing: Listing,
    pub notes: Notes,
    /// Per address from $4000, the class letter (map.txt).
    pub map: Vec<u8>,
    /// The memory image (image.bin; empty if missing).
    pub image: Vec<u8>,
}

impl Saved {
    /// Reassemble the saved listing.asm and compare with image.bin.
    pub fn verify(&self) -> Proof {
        match (std::fs::read_to_string(self.dir.join("listing.asm")), self.image.len() == 65536) {
            (Ok(text), true) => verify::verify(&text, &self.image),
            _ => Proof { errors: vec!["listing.asm or image.bin is missing".into()], ..Default::default() },
        }
    }
}

pub fn load_saved(dir: &Path) -> Result<Saved, String> {
    let r = |n: &str| std::fs::read_to_string(dir.join(n)).map_err(|e| format!("{}: {e}", dir.join(n).display()));
    let summary: Summary = serde_json::from_str(&r("study.json")?).map_err(|e| e.to_string())?;
    let listing: Listing = serde_json::from_str(&r("lines.json")?).map_err(|e| e.to_string())?;
    let map = r("map.txt").unwrap_or_default().into_bytes();
    let image = std::fs::read(dir.join("image.bin")).unwrap_or_default();
    Ok(Saved { dir: dir.to_path_buf(), summary, listing, notes: Notes::load(dir), map, image })
}

/// The newest study in `studies` (by its study.json's time).
pub fn latest(studies: &Path) -> Option<PathBuf> {
    std::fs::read_dir(studies)
        .ok()?
        .flatten()
        .filter(|e| e.path().join("study.json").is_file())
        .max_by_key(|e| e.path().join("study.json").metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// The user's studies folder as the studio puts it (Linux: the XDG data
/// directory's `ferrite/studies`); tools without the studio use this.
pub fn default_studies_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(data.join("ferrite/studies"))
}

impl Saved {
    /// The listing line index of `addr` (its first line with bytes).
    fn line_of(&self, addr: u16) -> Option<usize> {
        self.listing.lines.iter().position(|l| l.addr == addr && l.kind != listing::LineKind::Note)
    }

    /// The address of a label (or `$XXXX`).
    pub fn resolve(&self, s: &str) -> Option<u16> {
        let t = s.trim();
        if let Some(h) = t.strip_prefix('$').or_else(|| t.strip_prefix("0x")) {
            return u16::from_str_radix(h, 16).ok();
        }
        if let Ok(v) = t.parse::<u16>() {
            return Some(v);
        }
        self.listing.lines.iter().find(|l| l.label.as_deref() == Some(t)).map(|l| l.addr)
    }

    /// A routine, as the study lists it: its lines with idiom comments,
    /// what calls or jumps to it, and its cost if it is a hot routine.
    pub fn explain(&self, addr: u16) -> Result<String, String> {
        let k = self.line_of(addr).ok_or_else(|| format!("${addr:04X} is not the start of a line of the study"))?;
        let first = &self.listing.lines[k];
        if !matches!(first.kind, listing::LineKind::Code | listing::LineKind::CodeBytes) {
            return Err(format!("${addr:04X} is {} in the study, not code", first.class.map(|c| c.name()).unwrap_or("not classified")));
        }
        let name = first.label.clone().unwrap_or_else(|| format!("${addr:04X}"));
        let mut s = format!("{name} (${addr:04X}), from the study of {}:\n", self.summary.name);
        let refs: Vec<String> = self
            .listing
            .lines
            .iter()
            .filter(|l| {
                (l.text.starts_with("CALL ") || l.text.starts_with("JP ") || l.text.starts_with("JR ") || l.text.starts_with("DJNZ "))
                    && l.text.rsplit([' ', ',']).next() == Some(name.as_str())
            })
            .take(16)
            .map(|l| format!("{} at ${:04X}", l.text.split(' ').next().unwrap_or(""), l.addr))
            .collect();
        if !refs.is_empty() {
            s += &format!("Reached from: {}\n", refs.join(", "));
        }
        if let Some(h) = self.summary.hot.iter().find(|h| h.entry == addr) {
            s += &format!("Cost: {:.0} T-states a call (contention included), {:.2} calls a frame, {:.1}% of the time\n", h.t_per_call, h.per_frame, h.share * 100.0);
            for w in &h.why {
                s += &format!("Why it is fast: {w}\n");
            }
        }
        let mut n = 0;
        for l in &self.listing.lines[k..] {
            if l.kind == listing::LineKind::Note {
                break;
            }
            if n > 0 && l.label.as_ref().is_some_and(|x| x.starts_with("sub_") || x.starts_with("isr_")) {
                break;
            }
            let lab = l.label.as_ref().map(|x| format!("{x}:")).unwrap_or_default();
            s += &format!("${:04X}  {lab:<14}{}", l.addr, l.text);
            if !l.comment.is_empty() {
                s += &format!("  ; {}", l.comment);
            }
            s.push('\n');
            n += 1;
            let t = l.text.as_str();
            if n >= 120 || ((t == "RET" || t == "RETI" || t == "JP (HL)" || t.starts_with("JP ")) && !self.listing.lines.get(k + n).is_some_and(|x| x.label.as_ref().is_some_and(|x| x.starts_with("loc_")))) {
                break;
            }
        }
        Ok(s)
    }

    /// The cheat finder's candidates for an event.
    pub fn counters(&self, event: Option<cheat::Event>) -> String {
        let mut s = String::new();
        for c in self.summary.cheats.iter().filter(|c| event.is_none_or(|e| c.event == e)) {
            s += &format!("${:04X} ({}): {}. {}", c.addr, c.addr, c.event.what(), c.evidence);
            if let Some((pc, t)) = &c.writer {
                s += &format!(". Changed by {t} at ${pc:04X}");
            }
            if !c.poke.is_empty() {
                let p: Vec<String> = c.poke.iter().map(|p| format!("POKE {},{}", p.addr, p.value)).collect();
                s += &format!(". {}", p.join(": "));
            }
            match (&c.proof, c.proved) {
                (Some(p), true) => s += &format!(". Proved by replay: {p}"),
                (Some(p), false) => s += &format!(". Not proved: {p}"),
                _ => {}
            }
            s.push('\n');
        }
        if s.is_empty() {
            s = "No candidates: the session saw no such changes (play longer, or mark the moments with Alt+M).\n".into();
        }
        s
    }

    /// The summary in words.
    pub fn describe(&self) -> String {
        let sm = &self.summary;
        let mut t = format!("Study of {} ({}), {:.1} s of play. {}\n", sm.name, sm.model, sm.seconds, OWNERSHIP);
        t += &format!(
            "Coverage {:.1}% of RAM ({:.1}% without the screen): code {} bytes in {} instructions, self-modifying {}, data {}, variables {}, buffers {}, unknown {}.\n",
            sm.split.ram_pct, sm.split.program_pct, sm.split.code, sm.split.instructions, sm.split.smc, sm.split.data, sm.split.var, sm.split.buffer, sm.split.unknown
        );
        let labels: Vec<String> = sm.labels.iter().map(|(k, v)| format!("{v} {k}")).collect();
        t += &format!("Labels: {}.\n", labels.join(", "));
        t += &format!("Reassembly: {}.\n", sm.proof.summary());
        let idioms: Vec<String> = sm.idioms.iter().map(|(k, v)| format!("{k} x{v}")).collect();
        t += &format!("Idioms: {}.\n", idioms.join(", "));
        for h in sm.hot.iter().take(6) {
            t += &format!("Hot: {} (${:04X}) {:.0} T-states a call, {:.2} a frame, {:.1}%.\n", h.name, h.entry, h.t_per_call, h.per_frame, h.share * 100.0);
        }
        let proved: Vec<String> = sm.cheats.iter().filter(|c| c.proved).map(|c| format!("${:04X}", c.addr)).collect();
        t += &format!("Cheats: {} candidates, proved by replay: {}.\n", sm.cheats.len(), if proved.is_empty() { "none".into() } else { proved.join(", ") });
        t
    }
}
