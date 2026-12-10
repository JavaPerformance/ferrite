//! S6: the memory budget of a build. A map of all 64K (and, on the 128K,
//! of each 16K bank) with every byte's owner: ROM, screen, attributes,
//! system variables, the BASIC area; compiled code by function, Kit
//! modules, runtime routines, hand-written code; data and tables by
//! symbol, far-call stubs, stack, heap and free space. Built from the
//! assembled listing (each line's origin: `Build::origins`), the Kit's
//! layout and the tape report; a running machine's state (system
//! variables, SP, the deepest stack seen) can be laid over it.
//!
//! Also the bytes each source line compiled to (the Editor's bytes
//! column: every byte of a function goes to a line, code without a
//! source line to the function's first line, so a function's lines add
//! up to its size), and the move analysis: what moving functions or a
//! variable into a 128K bank would save and cost, and whether the
//! banking rules (M8, M8.1, M10b) allow it. The analysis runs the
//! banking planner's own checks on the plan with the move made; it does
//! not rebuild.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use crate::banking::{self, BANK_SIZE, MARKER, Plan, STUB_BYTES};
use crate::project::ProjectBuild;
use crate::{Build, Origin};


/// What a byte is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Rom,
    Screen,
    Attributes,
    SysVars,
    Basic,
    Code,
    Kit,
    Runtime,
    Asm,
    FarCalls,
    Data,
    Stack,
    Heap,
    Free,
}

impl Kind {
    pub const ALL: [Kind; 14] = [
        Kind::Rom,
        Kind::Screen,
        Kind::Attributes,
        Kind::SysVars,
        Kind::Basic,
        Kind::Code,
        Kind::Kit,
        Kind::Runtime,
        Kind::Asm,
        Kind::FarCalls,
        Kind::Data,
        Kind::Stack,
        Kind::Heap,
        Kind::Free,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Rom => "ROM",
            Kind::Screen => "screen pixels",
            Kind::Attributes => "attributes",
            Kind::SysVars => "system variables",
            Kind::Basic => "BASIC area",
            Kind::Code => "compiled code",
            Kind::Kit => "Kit modules",
            Kind::Runtime => "runtime routines",
            Kind::Asm => "hand-written code",
            Kind::FarCalls => "far calls",
            Kind::Data => "data and tables",
            Kind::Stack => "stack",
            Kind::Heap => "heap",
            Kind::Free => "free",
        }
    }

    /// Short id (the AI tool's text).
    pub fn id(self) -> &'static str {
        match self {
            Kind::Rom => "rom",
            Kind::Screen => "screen",
            Kind::Attributes => "attrs",
            Kind::SysVars => "sysvars",
            Kind::Basic => "basic",
            Kind::Code => "code",
            Kind::Kit => "kit",
            Kind::Runtime => "runtime",
            Kind::Asm => "asm",
            Kind::FarCalls => "far",
            Kind::Data => "data",
            Kind::Stack => "stack",
            Kind::Heap => "heap",
            Kind::Free => "free",
        }
    }

    /// Program bytes (what the build put there).
    pub fn is_program(self) -> bool {
        matches!(self, Kind::Code | Kind::Kit | Kind::Runtime | Kind::Asm | Kind::FarCalls | Kind::Data | Kind::Heap)
    }
}

/// A run of bytes with one owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// CPU address of the first byte ($C000-$FFFF for a bank's).
    pub start: u16,
    pub len: u32,
    pub kind: Kind,
    /// Function, symbol, module or area name.
    pub name: String,
    /// Project path and 1-based line of its definition (0: none).
    pub file: Option<String>,
    pub line: u32,
}

impl Region {
    pub fn end(&self) -> u32 {
        self.start as u32 + self.len
    }

    pub fn contains(&self, a: u16) -> bool {
        (self.start as u32..self.end()).contains(&(a as u32))
    }
}

/// The 64K the CPU sees, or one 16K bank (at $C000).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Area {
    /// `None`: the 64K; `Some(n)`: RAM bank n.
    pub bank: Option<u8>,
    pub base: u16,
    pub size: u32,
    /// In address order, covering the area without gaps.
    pub regions: Vec<Region>,
}

impl Area {
    /// Bytes per kind, in [`Kind::ALL`]'s order (kinds with none left out).
    pub fn totals(&self) -> Vec<(Kind, u32)> {
        let mut t: HashMap<Kind, u32> = HashMap::new();
        for r in &self.regions {
            *t.entry(r.kind).or_default() += r.len;
        }
        Kind::ALL.iter().filter_map(|k| t.get(k).map(|n| (*k, *n))).collect()
    }

    pub fn bytes(&self, k: Kind) -> u32 {
        self.regions.iter().filter(|r| r.kind == k).map(|r| r.len).sum()
    }

    /// The largest free block: start and length.
    pub fn largest_free(&self) -> Option<(u16, u32)> {
        self.regions.iter().filter(|r| r.kind == Kind::Free).max_by_key(|r| (r.len, std::cmp::Reverse(r.start))).map(|r| (r.start, r.len))
    }

    pub fn at(&self, a: u16) -> Option<&Region> {
        let i = self.regions.partition_point(|r| r.end() <= a as u32);
        self.regions.get(i).filter(|r| r.contains(a))
    }

    pub fn title(&self) -> String {
        match self.bank {
            None => "64K".into(),
            Some(b) => format!("bank {b}"),
        }
    }
}

/// One function's code: its size (every byte the build gave it) and
/// where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionBytes {
    pub name: String,
    pub file: String,
    /// 1-based: the definition's line, and the last line its code has.
    pub line: u32,
    pub last: u32,
    pub bytes: u32,
    pub bank: Option<u8>,
    /// Lowest address of its code.
    pub addr: u16,
}

/// The bytes a source line compiled to (C and BASIC).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineBytes {
    pub file: String,
    /// 1-based.
    pub line: u32,
    pub bytes: u32,
    /// The function whose code it is (a line inlined into several
    /// functions has a row for each).
    pub function: String,
}

/// A source line's code at an address (hover in the map).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineSpan {
    pub bank: Option<u8>,
    pub addr: u16,
    pub len: u16,
    pub file: u32,
    pub line: u32,
}

/// The whole map.
#[derive(Clone, Debug, Default)]
pub struct MemMap {
    /// 128K-class machine: banks are listed.
    pub model128: bool,
    /// The 64K CPU view (on the 128K: ROM, bank 5, bank 2, bank 0 at
    /// $C000, as at start-up; `paged` when a machine says otherwise).
    pub main: Area,
    /// 128K: banks 0-7 (2 and 5 are the 64K's $8000 and $4000).
    pub banks: Vec<Area>,
    /// The bank at $C000 in `main` (0 unless a live machine paged another).
    pub paged: u8,
    /// Where the machine stack starts (RAMTOP+1 after the loader's CLEAR).
    pub stack_top: Option<u16>,
    /// The stack's depth: measured (live) or not.
    pub stack_measured: bool,
    pub entry: u16,
    pub functions: Vec<FunctionBytes>,
    pub lines: Vec<LineBytes>,
    /// Code by source line, by address (main memory and banks).
    pub spans: Vec<LineSpan>,
    pub files: Vec<String>,
}

/// A running machine's state laid over the build's map.
#[derive(Clone, Debug, Default)]
pub struct Live<'a> {
    /// The CPU's 64K.
    pub mem: &'a [u8],
    pub sp: u16,
    /// The lowest SP (or stack write) seen since the program started.
    pub deepest: Option<u16>,
    /// The RAM bank at $C000 (128K).
    pub paged: Option<u8>,
}

/// Bytes the map shows for the stack while nothing measured it.
pub const STACK_GUESS: u32 = 64;

/// ROM sizes and the fixed areas.
const SCREEN: (u32, u32) = (0x4000, 0x5800);
const ATTRS: (u32, u32) = (0x5800, 0x5B00);
const CHANS_48: u32 = 0x5CB6;
const PROG_48: u32 = 0x5CCB;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Label {
    kind: Kind,
    name: String,
    file: Option<String>,
    line: u32,
}

/// Painting owners byte by byte, then runs of one owner become regions.
struct Canvas {
    base: u32,
    cells: Vec<u32>,
}

struct Labels {
    list: Vec<Label>,
    index: HashMap<Label, u32>,
}

impl Labels {
    fn id(&mut self, l: Label) -> u32 {
        if let Some(&i) = self.index.get(&l) {
            return i;
        }
        let i = self.list.len() as u32;
        self.list.push(l.clone());
        self.index.insert(l, i);
        i
    }
}

impl Canvas {
    fn new(base: u32, size: u32, free: u32) -> Canvas {
        Canvas { base, cells: vec![free; size as usize] }
    }

    fn paint(&mut self, from: u32, to: u32, id: u32) {
        let (a, b) = (from.max(self.base), to.min(self.base + self.cells.len() as u32));
        for c in a..b.max(a) {
            self.cells[(c - self.base) as usize] = id;
        }
    }

    /// Paint only bytes now owned by `under`.
    fn paint_over(&mut self, from: u32, to: u32, id: u32, under: &[u32]) {
        let (a, b) = (from.max(self.base), to.min(self.base + self.cells.len() as u32));
        for c in a..b.max(a) {
            let x = &mut self.cells[(c - self.base) as usize];
            if under.contains(x) {
                *x = id;
            }
        }
    }

    fn area(&self, bank: Option<u8>, labels: &Labels) -> Area {
        let mut regions: Vec<Region> = Vec::new();
        let mut i = 0usize;
        while i < self.cells.len() {
            let id = self.cells[i];
            let mut j = i + 1;
            while j < self.cells.len() && self.cells[j] == id {
                j += 1;
            }
            let l = &labels.list[id as usize];
            regions.push(Region { start: (self.base + i as u32) as u16, len: (j - i) as u32, kind: l.kind, name: l.name.clone(), file: l.file.clone(), line: l.line });
            i = j;
        }
        Area { bank, base: self.base as u16, size: self.cells.len() as u32, regions }
    }
}

/// The label a line of assembler defines (column 0, not an EQU, not a
/// local `.name`).
fn line_label(src: &str) -> Option<&str> {
    let c = src.chars().next()?;
    if !(c.is_ascii_alphabetic() || c == '_') {
        return None;
    }
    let end = src.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')).unwrap_or(src.len());
    let name = &src[..end];
    let rest = src[end..].trim_start_matches(':').trim_start();
    let word = rest.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    if word == "equ" || word == "=" || word == "defl" || name.contains('.') {
        return None;
    }
    Some(name)
}

/// Data length of the BASIC loader (the first tape's program header).
fn basic_len(out: &zx_pack::BuildOutput) -> Option<u32> {
    let tap = out.files.iter().find(|f| f.name.ends_with(".tap"))?;
    let d = &tap.data;
    // [len lo, len hi, flag 0, type 0, name 10, data length 2, ...]
    if d.len() >= 21 && d[2] == 0 && d[3] == 0 {
        return Some(u16::from_le_bytes([d[14], d[15]]) as u32);
    }
    None
}

fn word(mem: &[u8], a: usize) -> u32 {
    mem[a] as u32 | (mem[a + 1] as u32) << 8
}

/// The map of a project build. `model128`: the machine has banks (the
/// manifest's machine, or the one running it).
pub fn of_project(pb: &ProjectBuild, model128: bool, live: Option<&Live>) -> MemMap {
    of_parts(&pb.build, Some(&pb.output), pb.kit.as_ref(), model128, live)
}

/// [`of_project`] from its parts: the program, the tape output (the
/// loader, CLEAR, binary blocks) and the Kit's layout, when there are.
pub fn of_parts(b: &Build, output: Option<&zx_pack::BuildOutput>, kit: Option<&crate::kit::KitBuild>, model128: bool, live: Option<&Live>) -> MemMap {
    let mut labels = Labels { list: Vec::new(), index: HashMap::new() };
    let free = labels.id(Label { kind: Kind::Free, name: "free".into(), file: None, line: 0 });
    let mut main = Canvas::new(0, 0x10000, free);
    let mut banks: Vec<Canvas> = (0..8).map(|_| Canvas::new(0xC000, BANK_SIZE, free)).collect();
    let mut id = |k: Kind, n: &str| labels.id(Label { kind: k, name: n.into(), file: None, line: 0 });
    // The machine's own areas.
    let rom = id(Kind::Rom, if model128 { "ROM (128K: two ROMs, one paged at a time)" } else { "ROM" });
    main.paint(0, 0x4000, rom);
    let scr = id(Kind::Screen, "screen pixels");
    main.paint(SCREEN.0, SCREEN.1, scr);
    let att = id(Kind::Attributes, "attributes");
    main.paint(ATTRS.0, ATTRS.1, att);
    let pbuf = id(Kind::SysVars, if model128 { "128K system variables" } else { "printer buffer" });
    main.paint(0x5B00, 0x5C00, pbuf);
    let sv = id(Kind::SysVars, "system variables");
    main.paint(0x5C00, CHANS_48, sv);
    // The BASIC area: channels, the loader program, its variables and
    // the workspace (from the live system variables when they are sane).
    let basic = id(Kind::Basic, "BASIC area (channels, the loader, variables, workspace)");
    let clear = output.and_then(|o| o.report.clear).map(|c| c as u32);
    let sys = live.and_then(|l| {
        let m = l.mem;
        if m.len() < 0x10000 {
            return None;
        }
        let (chans, prog, vars, eline, stkend, ramtop) = (word(m, 0x5C4F), word(m, 0x5C53), word(m, 0x5C4B), word(m, 0x5C59), word(m, 0x5C65), word(m, 0x5CB2));
        (chans >= CHANS_48 && chans < prog && prog <= vars && vars <= eline && eline <= stkend && stkend < ramtop && ramtop < 0x10000).then_some((stkend, ramtop))
    });
    let basic_end = match sys {
        Some((stkend, _)) => stkend,
        None => PROG_48 + output.and_then(basic_len).unwrap_or(0) + 64,
    };
    main.paint(CHANS_48, basic_end.min(0x10000), basic);
    // The machine stack: below the Kit's STACK_TOP when the build has
    // one (its start-up moves SP there), else below RAMTOP.
    let kit_top = kit.and(b.symbol("STACK_TOP")).map(|t| t as u32).filter(|&t| t > 0x5D00);
    let top = kit_top.or(sys.map(|s| s.1 + 1)).or(clear.map(|c| c + 1));
    let mut stack_measured = false;
    if let Some(top) = top {
        let st = id(Kind::Stack, "machine stack");
        let deepest = live.map(|l| l.deepest.unwrap_or(l.sp).min(l.sp) as u32).filter(|&d| d < top && top - d <= 0x4000);
        let from = match deepest {
            Some(d) => {
                stack_measured = true;
                d
            }
            None => top.saturating_sub(STACK_GUESS),
        };
        main.paint_over(from, top, st, &[free, basic]);
    }
    // Tape blocks (binary files loaded at an address; the build's own
    // code blocks are painted over by the listing below).
    for blk in output.iter().flat_map(|o| o.report.blocks.iter()) {
        let l = id(Kind::Data, &format!("block {}", blk.name));
        let (a, n) = (blk.addr as u32, blk.len as u32);
        match blk.bank {
            Some(k) if (k as usize) < banks.len() => banks[k as usize].paint(a, a + n, l),
            Some(_) => {}
            None => main.paint(a, a + n, l),
        }
    }
    // The Kit's reserved blocks.
    let mut kit_paths: HashMap<String, String> = HashMap::new();
    if let Some(k) = kit {
        for p in &k.placements {
            let l = if p.module.is_empty() || p.name.contains("heap") {
                id(Kind::Heap, &format!("heap ({})", p.name))
            } else {
                id(Kind::Data, &format!("{} (Kit {})", p.name, p.module))
            };
            main.paint(p.addr as u32, p.addr as u32 + p.size as u32, l);
        }
        for md in &k.modules {
            kit_paths.insert(zx_pack::include::normalise(&md.path), md.name.clone());
        }
        // The IM2 vector table and the interrupt's jump, which the Kit's
        // start-up writes (no listing line has them).
        if let Some(pg) = b.symbol("IM2_PAGE").filter(|&pg| (0x40..0xFF).contains(&pg)) {
            let t = pg as u32 * 256;
            main.paint(t, t + 257, id(Kind::Data, "IM2 vector table (Kit core)"));
            let j = (pg as u32 + 1) * 0x101;
            main.paint(j, j + 3, id(Kind::Kit, "Kit core: the interrupt's jump to kit_isr"));
        }
    }
    let heap = (b.symbol("__zxc_heap"), b.symbol("__zxc_heap_end"));
    if let (Some(h0), Some(h1)) = heap
        && h1 > h0
    {
        let l = id(Kind::Heap, "heap");
        main.paint(h0 as u32, h1 as u32, l);
    }
    // The listing: every assembled line by its origin.
    let m = &b.module;
    let own = banking::owners(m, &b.backend);
    let file_name = |f: u32| m.files.get(f as usize).map(|x| x.path.clone());
    // A function's line: its definition, else its first located line.
    let mut fn_loc: Vec<Option<(u32, u32)>> = m.functions.iter().map(|f| (f.loc.line > 0).then_some((f.loc.file, f.loc.line))).collect();
    for (l, o) in b.backend.code.iter().zip(&own.code) {
        if let Some(k) = o
            && fn_loc[*k].is_none()
            && l.loc.line > 0
        {
            fn_loc[*k] = Some((l.loc.file, l.loc.line));
        }
    }
    let banked: HashMap<&str, u8> = match &b.bank_map {
        Some(bm) => bm.banks.iter().flat_map(|u| u.functions.iter().map(move |f| (f.0.as_str(), u.bank))).collect(),
        None => HashMap::new(),
    };
    let stub_of: HashMap<&str, &str> = m.functions.iter().filter(|f| banked.contains_key(f.name.as_str())).map(|f| (f.symbol.as_str(), f.name.as_str())).collect();
    let mut files: Vec<String> = Vec::new();
    let mut file_ix: HashMap<String, u32> = HashMap::new();
    let mut spans: Vec<LineSpan> = Vec::new();
    let mut line_bytes: HashMap<(String, u32, String), u32> = HashMap::new();
    let mut fns: HashMap<usize, FunctionBytes> = HashMap::new();
    let mut asm_label: HashMap<usize, (String, u32)> = HashMap::new();
    let mut gen_label = String::new();
    for l in &b.assembly.listing {
        let origin = b.origins.get(l.line.wrapping_sub(1)).copied().unwrap_or(Origin::Gen);
        let src = l.source.as_str();
        match origin {
            Origin::Asm { file, line } => {
                if let Some(n) = line_label(src) {
                    asm_label.insert(file, (n.to_string(), line));
                }
            }
            Origin::Gen => {
                if let Some(n) = line_label(src) {
                    gen_label = n.to_string();
                }
            }
            _ => {}
        }
        if l.bytes.is_empty() {
            continue;
        }
        let (a, n) = (l.address as u32, l.bytes.len() as u32);
        let label = match origin {
            Origin::Code(i) => match own.code.get(i).copied().flatten() {
                Some(k) => {
                    let f = &m.functions[k];
                    let (lf, ll) = fn_loc[k].unwrap_or((0, 0));
                    let path = file_name(lf).unwrap_or_default();
                    // The line's bytes (no line: the function's own).
                    let at = b.backend.code[i].loc;
                    let (sf, sl) = if at.line > 0 { (file_name(at.file).unwrap_or_default(), at.line) } else { (path.clone(), ll) };
                    *line_bytes.entry((sf.clone(), sl, f.name.clone())).or_default() += n;
                    let e = fns.entry(k).or_insert_with(|| FunctionBytes {
                        name: f.name.clone(),
                        file: path.clone(),
                        line: ll,
                        last: ll,
                        bytes: 0,
                        bank: l.bank,
                        addr: l.address,
                    });
                    e.bytes += n;
                    e.addr = e.addr.min(l.address);
                    if sf == e.file {
                        e.last = e.last.max(sl);
                    }
                    let fi = *file_ix.entry(sf.clone()).or_insert_with(|| {
                        files.push(sf.clone());
                        files.len() as u32 - 1
                    });
                    match spans.last_mut() {
                        Some(s) if s.bank == l.bank && s.file == fi && s.line == sl && s.addr as u32 + s.len as u32 == a => s.len += n as u16,
                        _ => spans.push(LineSpan { bank: l.bank, addr: l.address, len: n as u16, file: fi, line: sl }),
                    }
                    Label { kind: Kind::Code, name: f.name.clone(), file: Some(path), line: ll }
                }
                None => Label { kind: Kind::Code, name: "compiled code".into(), file: None, line: 0 },
            },
            Origin::Data(i) | Origin::Bss(i) => {
                let o = if matches!(origin, Origin::Data(_)) { own.data.get(i) } else { own.bss.get(i) };
                match o.copied().flatten() {
                    Some(g) => {
                        let g = &m.globals[g];
                        let (file, line) = match g.dbg {
                            Some((_, loc)) if loc.line > 0 => (file_name(loc.file), loc.line),
                            _ => (None, 0),
                        };
                        Label { kind: Kind::Data, name: g.name.clone(), file, line }
                    }
                    None => Label { kind: Kind::Data, name: "constants and literals".into(), file: None, line: 0 },
                }
            }
            Origin::Asm { file, .. } => {
                let path = b.asm_sources.get(file).map(|s| s.path.clone()).unwrap_or_default();
                let (name, line) = asm_label.get(&file).cloned().unwrap_or_else(|| (String::new(), 0));
                match kit_paths.get(&zx_pack::include::normalise(&path)) {
                    Some(md) => Label { kind: Kind::Kit, name: if name.is_empty() { format!("Kit {md}") } else { format!("Kit {md}: {name}") }, file: Some(path), line },
                    None => {
                        let data = src.split_whitespace().next().is_some_and(|w| {
                            let w = w.to_ascii_lowercase();
                            ["db", "dw", "ds", "defb", "defw", "defs", "defm", "dm", "incbin", "block"].contains(&w.as_str())
                        }) || src.split_whitespace().nth(1).is_some_and(|w| ["db", "dw", "ds", "defb", "defw", "defs", "defm", "incbin"].contains(&w.to_ascii_lowercase().as_str()));
                        let kind = if data { Kind::Data } else { Kind::Asm };
                        Label { kind, name: if name.is_empty() { path.clone() } else { name }, file: Some(path), line }
                    }
                }
            }
            Origin::Runtime { module, .. } => {
                let md = zxc_rt::MODULES.get(module).map_or("runtime", |x| x.name);
                Label { kind: Kind::Runtime, name: format!("zxc runtime: {md}"), file: None, line: 0 }
            }
            Origin::Gen => {
                let g = gen_label.as_str();
                if let Some(f) = stub_of.get(g) {
                    Label { kind: Kind::FarCalls, name: format!("far-call stub: {f}"), file: None, line: 0 }
                } else if g.starts_with("__zxc_far") || g.starts_with("__zxc_fjp") || g.starts_with("__zxc_ret") || g.starts_with("__zxc_b") && !g.starts_with("__zxc_bss") {
                    Label { kind: Kind::FarCalls, name: "far-call trampolines and the bank check".into(), file: None, line: 0 }
                } else if src.to_ascii_lowercase().contains(" ds ") || g == "GX_TAB" {
                    Label { kind: Kind::Data, name: g.to_string(), file: None, line: 0 }
                } else {
                    Label { kind: Kind::Runtime, name: if g.is_empty() { "start-up".into() } else { format!("start-up ({g})") }, file: None, line: 0 }
                }
            }
        };
        let li = labels.id(label);
        match l.bank {
            Some(k) if (k as usize) < banks.len() => banks[k as usize].paint(a, a + n, li),
            Some(_) => {}
            None => main.paint(a, a + n, li),
        }
    }
    // Zero-initialised data the listing shows without bytes.
    let (b0, b1) = b.bss;
    if b1 > b0 {
        let zl = labels.id(Label { kind: Kind::Data, name: "zero-initialised data".into(), file: None, line: 0 });
        main.paint_over(b0 as u32, b1 as u32, zl, &[free]);
    }
    // The bank at $C000 in the 64K: bank 0 at start; a live machine's.
    let paged = live.and_then(|l| l.paged).unwrap_or(0);
    let mut out_banks = Vec::new();
    if model128 {
        // Bank 0's content is what the build put at $C000 in main memory.
        let mut c0 = Canvas::new(0xC000, BANK_SIZE, free);
        c0.cells.copy_from_slice(&main.cells[0xC000..]);
        banks[0] = c0;
        if paged != 0 {
            let cells = banks[paged as usize].cells.clone();
            main.cells[0xC000..].copy_from_slice(&cells);
        }
        for (k, c) in banks.iter().enumerate() {
            let a = match k {
                5 => {
                    let mut c5 = Canvas::new(0xC000, BANK_SIZE, free);
                    c5.cells.copy_from_slice(&main.cells[0x4000..0x8000]);
                    c5.area(Some(5), &labels)
                }
                2 => {
                    let mut c2 = Canvas::new(0xC000, BANK_SIZE, free);
                    c2.cells.copy_from_slice(&main.cells[0x8000..0xC000]);
                    c2.area(Some(2), &labels)
                }
                _ => c.area(Some(k as u8), &labels),
            };
            out_banks.push(a);
        }
    }
    let mut functions: Vec<FunctionBytes> = fns.into_values().collect();
    functions.sort_by_key(|f| (f.bank.map_or(0, |b| b as u32 + 1), f.addr));
    let mut lines: Vec<LineBytes> = line_bytes.into_iter().map(|((file, line, function), bytes)| LineBytes { file, line, bytes, function }).collect();
    lines.sort_by(|a, b| (&a.file, a.line, &a.function).cmp(&(&b.file, b.line, &b.function)));
    MemMap {
        model128,
        main: main.area(None, &labels),
        banks: out_banks,
        paged,
        stack_top: top.map(|t| t.min(0xFFFF) as u16),
        stack_measured,
        entry: b.entry,
        functions,
        lines,
        spans,
        files,
    }
}

/// The bytes of each C or BASIC line of a build and each function's size
/// (the Editor's bytes column; see [`MemMap::lines`]).
pub fn source_bytes(b: &Build) -> (Vec<LineBytes>, Vec<FunctionBytes>) {
    let m = of_parts(b, None, None, false, None);
    (m.lines, m.functions)
}

impl MemMap {
    /// The area shown for `bank` (`None`: the 64K).
    pub fn area(&self, bank: Option<u8>) -> &Area {
        match bank {
            Some(b) => self.banks.iter().find(|a| a.bank == Some(b)).unwrap_or(&self.main),
            None => &self.main,
        }
    }

    /// The source line of the code at `a` (in `bank`, or main memory).
    pub fn line_at(&self, bank: Option<u8>, a: u16) -> Option<(&str, u32)> {
        // Spans: `None` is the build's main memory (bank 0 at $C000).
        let (bank, a) = match bank {
            None if a >= 0xC000 && self.paged != 0 => (Some(self.paged), a),
            None | Some(0) => (None, a),
            Some(5) => (None, a.wrapping_sub(0x8000)),
            Some(2) => (None, a.wrapping_sub(0x4000)),
            b => (b, a),
        };
        self.spans
            .iter()
            .find(|s| s.bank == bank && (s.addr as u32..s.addr as u32 + s.len as u32).contains(&(a as u32)))
            .map(|s| (self.files[s.file as usize].as_str(), s.line))
    }

    pub fn function(&self, name: &str) -> Option<&FunctionBytes> {
        self.functions.iter().find(|f| f.name == name)
    }

    /// The map as text: the 64K's regions (free and program ones merged
    /// by name), the totals, and each bank.
    pub fn text(&self, detail: bool) -> String {
        let mut s = String::new();
        let area = |s: &mut String, a: &Area| {
            let _ = writeln!(s, "{} ({} bytes at ${:04X}):", a.title(), a.size, a.base);
            if detail {
                for r in &a.regions {
                    let src = match &r.file {
                        Some(f) if r.line > 0 => format!("  {f}:{}", r.line),
                        Some(f) => format!("  {f}"),
                        None => String::new(),
                    };
                    let _ = writeln!(s, "  ${:04X}-${:04X} {:>6}  {:<8} {}{src}", r.start, r.end() - 1, r.len, r.kind.id(), r.name);
                }
            }
            let tot: Vec<String> = a.totals().iter().map(|(k, n)| format!("{} {n}", k.id())).collect();
            let _ = writeln!(s, "  totals: {}", tot.join(", "));
            match a.largest_free() {
                Some((at, n)) => {
                    let _ = writeln!(s, "  free {} bytes, the largest block {n} at ${at:04X}-${:04X}", a.bytes(Kind::Free), at as u32 + n - 1);
                }
                None => {
                    let _ = writeln!(s, "  free 0 bytes");
                }
            }
        };
        area(&mut s, &self.main);
        if let Some(t) = self.stack_top {
            let _ = writeln!(s, "stack: below ${t:04X}{}", if self.stack_measured { " (depth measured)" } else { " (depth not measured: the map shows 64 bytes)" });
        }
        for b in &self.banks {
            if matches!(b.bank, Some(2) | Some(5)) {
                continue;
            }
            area(&mut s, b);
        }
        s
    }
}

// ----------------------------------------------------------------- moves

/// What a move would do (see the module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MoveReport {
    /// Functions and variables.
    pub names: Vec<String>,
    /// Variables only.
    pub data: bool,
    /// Their bytes (functions: code as the bank map counts it; with the
    /// variables').
    pub bytes: u32,
    /// The variables' share of `bytes`, and how many.
    pub data_bytes: u32,
    pub vars: usize,
    /// Where they are now (`None`: main memory; mixed: the first's).
    pub from: Option<u8>,
    pub to: u8,
    /// Bytes main memory gains (negative: it loses).
    pub freed_main: i64,
    /// Stub bytes added in main memory, and the trampoline (a bank's
    /// first far call adds it).
    pub stubs: u32,
    pub trampoline: u32,
    /// The bank's room before and after.
    pub bank_free: u32,
    pub fits: bool,
    /// Calls that become far, and that stop being far (call sites in the
    /// program).
    pub far_sites: usize,
    pub near_sites: usize,
    /// Extra T-states a far call costs over a plain CALL and RET.
    pub far_t: u32,
    /// Estimated hot (called in a loop or through a pointer: M10b).
    pub hot: bool,
    /// Measured: calls into them, T-states in them and in all, from a
    /// profile of T-states per address.
    pub profile: Option<(u64, u64, u64)>,
    /// Contention: the 128K/+2 and the +2A/+3, before and after.
    pub contention: Vec<String>,
    /// Why it may not move (empty: allowed).
    pub blockers: Vec<String>,
    /// Allowed, but take care.
    pub warnings: Vec<String>,
}

impl MoveReport {
    pub fn allowed(&self) -> bool {
        self.blockers.is_empty() && self.fits
    }

    /// One line.
    pub fn headline(&self) -> String {
        let what = if self.names.len() == 1 {
            self.names[0].clone()
        } else if self.vars > 0 && !self.data {
            format!("{} functions and {} variables", self.names.len() - self.vars, self.vars)
        } else {
            format!("{} {}", self.names.len(), if self.data { "variables" } else { "functions" })
        };
        let from = match self.from {
            Some(b) => format!("bank {b}"),
            None => "main memory".into(),
        };
        let verdict = if !self.blockers.is_empty() {
            "not allowed"
        } else if !self.fits {
            "does not fit"
        } else if self.warnings.is_empty() {
            "allowed"
        } else {
            "allowed, with warnings"
        };
        let split = if self.data_bytes > 0 && !self.data { format!(": {} of code, {} of data", self.bytes - self.data_bytes, self.data_bytes) } else { String::new() };
        format!("{what} ({} bytes{split}) from {from} to bank {}: {verdict}", self.bytes, self.to)
    }

    pub fn text(&self) -> String {
        let mut s = self.headline();
        s.push('\n');
        let _ = writeln!(
            s,
            "main memory: {} bytes {}{}",
            self.freed_main.abs(),
            if self.freed_main >= 0 { "freed" } else { "used" },
            if self.stubs + self.trampoline > 0 {
                format!(" (after {} bytes of far-call stubs{})", self.stubs, if self.trampoline > 0 { format!(" and a {}-byte trampoline", self.trampoline) } else { String::new() })
            } else {
                String::new()
            }
        );
        let _ = writeln!(s, "bank {}: {} bytes free now; {}", self.to, self.bank_free, if self.fits { format!("{} after", self.bank_free.saturating_sub(self.bytes)) } else { "it does not fit".into() });
        if !self.data {
            let _ = writeln!(
                s,
                "far calls: {} call sites become far ({} T more a call and return), {} stop being far{}",
                self.far_sites,
                self.far_t,
                self.near_sites,
                if self.hot { "; hot code (called in a loop or through a pointer)" } else { "" }
            );
            if let Some((calls, t_in, total)) = self.profile {
                let extra = calls as i64 * self.far_t as i64 * (self.far_sites > 0) as i64;
                let _ = writeln!(
                    s,
                    "profile: {calls} calls, {t_in} T in it of {total} T ({:.1} %); far calls would add about {extra} T ({:.1} %)",
                    100.0 * t_in as f64 / total.max(1) as f64,
                    100.0 * extra as f64 / total.max(1) as f64
                );
            }
        }
        for c in &self.contention {
            let _ = writeln!(s, "contention: {c}");
        }
        for b in &self.blockers {
            let _ = writeln!(s, "not allowed: {b}");
        }
        for w in &self.warnings {
            let _ = writeln!(s, "warning: {w}");
        }
        s
    }
}

/// The share of time code loses in contended memory, as measured on
/// Glimmerwood 2's `step` (M10b: -9.9 % with the play logic moved from
/// bank 1 to banks 4 and 6 on the 128K).
pub const CONTENDED_SHARE: f64 = 0.099;

/// Far-call cost over a CALL and RET (M8): the 128K ROM's paging, and
/// the Kit's.
pub const FAR_T_ROM: u32 = 355;
pub const FAR_T_KIT: u32 = 576;
/// The trampoline a bank's first far call brings (bytes, measured on a
/// `rom` build; a banked build's own is measured from its symbols).
pub const TRAMPOLINE_BYTES: u32 = 38;
/// What the first bank of all brings besides its trampoline: the return
/// entries (aligned to 64 bytes: up to 63 bytes of padding), their code
/// and the start-up bank check (measured: about).
pub const FIRST_BANK_BYTES: u32 = 127;

/// A bank's trampoline in this build (`__zxc_farN` to its `jp`), if it
/// has one.
fn trampoline_bytes(b: &Build) -> Option<u32> {
    (0..8u8).find_map(|k| Some(b.symbol(&format!("__zxc_fjp{k}"))? as u32 + 3 - b.symbol(&format!("__zxc_far{k}"))? as u32))
}

fn contended_128(b: u8) -> bool {
    banking::CONTENDED_128.contains(&b)
}

fn contended_2a(b: u8) -> bool {
    b >= 4
}

/// The plan the build has (from its bank map).
fn current_plan(b: &Build) -> Plan {
    let mut p = Plan::default();
    if let Some(bm) = &b.bank_map {
        for u in &bm.banks {
            for f in &u.functions {
                p.functions.insert(f.0.clone(), u.bank);
            }
            for d in &u.data {
                p.globals.insert(d.0.clone(), u.bank);
            }
        }
    }
    p
}

/// Banked functions estimated hot in bank `bank` (M10b's contention
/// hint's list).
pub fn hot_in_bank(b: &Build, bank: u8) -> Vec<String> {
    let Some(bm) = &b.bank_map else { return Vec::new() };
    bm.banks.iter().filter(|u| u.bank == bank).flat_map(|u| u.functions.iter().filter(|f| bm.hot.contains(&f.0)).map(|f| f.0.clone())).collect()
}

/// Banked variables the functions `names` name that are in a bank (the
/// data that has to move with them; M8's rule: only its bank's code sees
/// a banked variable), and the banked variables those point to.
pub fn banked_data_of(b: &Build, names: &[String]) -> Vec<String> {
    let m = &b.module;
    let plan = current_plan(b);
    if plan.globals.is_empty() {
        return Vec::new();
    }
    let own = banking::owners(m, &b.backend);
    let wanted: HashSet<usize> = m.functions.iter().enumerate().filter(|(_, f)| names.contains(&f.name)).map(|(i, _)| i).collect();
    let by_symbol: HashMap<&str, &str> = m.globals.iter().filter(|g| plan.globals.contains_key(&g.name)).map(|g| (g.symbol.as_str(), g.name.as_str())).collect();
    let mut out: Vec<String> = Vec::new();
    for (l, o) in b.backend.code.iter().zip(&own.code) {
        if o.is_some_and(|k| wanted.contains(&k)) {
            for id in crate::identifiers(&l.text()) {
                if let Some(g) = by_symbol.get(id.as_str())
                    && !out.iter().any(|x| x == g)
                {
                    out.push(g.to_string());
                }
            }
        }
    }
    // And the banked data they point to (a table of addresses moves with
    // what it points at: data_pointer_warnings otherwise).
    let mut i = 0;
    while i < out.len() {
        if let Some(g) = m.globals.iter().find(|g| g.name == out[i]) {
            for it in g.init.iter().flatten() {
                if let zxc_ir::Init::Addr(sym, _) = it
                    && let Some(t) = by_symbol.get(sym.as_str()).copied().or_else(|| m.globals.iter().find(|x| x.name == *sym && plan.globals.contains_key(&x.name)).map(|x| x.name.as_str()))
                    && !out.iter().any(|x| x == t)
                {
                    out.push(t.to_string());
                }
            }
        }
        i += 1;
    }
    out
}

/// What moving `names` (functions and variables) into `to` would do.
/// `model128`: the program's machines have banks. `profile`: T-states
/// per CPU address (the studio's profiler), if one was taken.
pub fn analyse_move(b: &Build, names: &[String], to: u8, model128: bool, profile: Option<&[u32]>) -> MoveReport {
    let m = &b.module;
    let mut r = MoveReport { names: names.to_vec(), to, ..Default::default() };
    let kit = b.options.runtime == zxc_rt::Runtime::Kit;
    r.far_t = if kit { FAR_T_KIT } else { FAR_T_ROM };
    let before = current_plan(b);
    let own = banking::owners(m, &b.backend);
    let sizes = banking::function_sizes(m, &b.backend, &own);
    let index: HashMap<&str, usize> = m.functions.iter().enumerate().map(|(i, f)| (f.name.as_str(), i)).collect();
    let fns: Vec<usize> = names.iter().filter_map(|n| index.get(n.as_str()).copied()).collect();
    let globals: Vec<&zxc_ir::Global> = names.iter().filter(|n| !index.contains_key(n.as_str())).filter_map(|n| m.globals.iter().find(|g| g.name == *n)).collect();
    let unknown: Vec<&str> = names.iter().filter(|n| !index.contains_key(n.as_str()) && !globals.iter().any(|g| g.name == **n)).map(|n| n.as_str()).collect();
    if !unknown.is_empty() || names.is_empty() {
        r.blockers.push(format!("{} is not a compiled function or variable of this build", unknown.join(", ")));
        return r;
    }
    r.data = fns.is_empty();
    if !model128 {
        r.blockers.push("the program's machine has no 128K banks (models in ferrite-game.toml)".into());
    }
    match to {
        2 | 5 => r.blockers.push(format!("bank {to} is always paged in (bank 5 at $4000, bank 2 at $8000): it is main memory")),
        8.. => r.blockers.push(format!("there is no bank {to} on the 128K (0-7)")),
        _ => {}
    }
    if kit && (to == 7 || to == 0) {
        r.blockers.push(format!("the Kit pages bank {to} at $C000 itself (the back screen is in bank 7, sprite frame data in bank 0)"));
    }
    if to == 0 && b.assembly.listing.iter().any(|l| l.bank.is_none() && l.address >= 0xC000 && !l.bytes.is_empty()) {
        r.blockers.push("bank 0 holds the program's own code and data at $C000 (paged in at start)".into());
    }
    let mut after = before.clone();
    after.auto.clear();
    for g in &globals {
        r.data_bytes += g.size as u32;
        let was = before.globals.get(&g.name).copied();
        if fns.is_empty() && r.from.is_none() {
            r.from = was;
        }
        after.globals.insert(g.name.clone(), to);
        if was.is_none() {
            r.freed_main += g.size as i64;
        }
        if g.external {
            r.blockers.push(format!("{} is defined in hand-written code (its place is the assembler's)", g.name));
        }
    }
    r.bytes += r.data_bytes;
    r.vars = globals.len();
    if !fns.is_empty() {
        r.from = fns.first().and_then(|&i| before.functions.get(&m.functions[i].name).copied());
        let irq = banking::interrupt_reach(m);
        for &i in &fns {
            let f = &m.functions[i];
            r.bytes += sizes[i];
            if f.name == "main" {
                r.blockers.push("main stays in main memory (the program starts there)".into());
            }
            if let Some(why) = banking::not_bankable(m, i, &irq) {
                r.blockers.push(format!("{}: {why}", f.name));
            }
            let was = before.functions.get(&f.name).copied();
            if was.is_none() {
                r.freed_main += sizes[i] as i64 - STUB_BYTES as i64;
                r.stubs += STUB_BYTES;
            }
            after.functions.insert(f.name.clone(), to);
        }
        let had_bank = before.functions.values().any(|&k| k == to);
        if !had_bank {
            r.trampoline = trampoline_bytes(b).unwrap_or(TRAMPOLINE_BYTES) + if before.functions.is_empty() { FIRST_BANK_BYTES } else { 0 };
            r.freed_main -= r.trampoline as i64;
        }
        // Call sites that become far or stop being far.
        let moved: HashSet<usize> = fns.iter().copied().collect();
        let bank_of = |p: &Plan, k: usize| p.functions.get(&m.functions[k].name).copied();
        for (i, f) in m.functions.iter().enumerate() {
            for bl in &f.blocks {
                for x in &bl.insts {
                    if let zxc_ir::Op::Call(zxc_ir::Callee::Direct(c), _) = &x.op
                        && let Some(&k) = index.get(c.as_str())
                        && (moved.contains(&k) || moved.contains(&i))
                    {
                        let far = |p: &Plan| bank_of(p, k).is_some() && bank_of(p, k) != bank_of(p, i);
                        match (far(&before), far(&after)) {
                            (false, true) => r.far_sites += 1,
                            (true, false) => r.near_sites += 1,
                            _ => {}
                        }
                    }
                }
            }
        }
        let hot = banking::hot_functions(m);
        r.hot = fns.iter().any(|&i| hot[i]);
        if let Some(p) = profile.filter(|p| p.len() >= 0x10000) {
            let total: u64 = p.iter().map(|&t| t as u64).sum();
            let map = of_parts(b, None, None, model128, None);
            let mut t_in = 0u64;
            let mut calls = 0u64;
            for &i in &fns {
                let f = &m.functions[i];
                let Some(fb) = map.function(&f.name) else { continue };
                if fb.bank.is_some() {
                    // (Banked code: the profile is by CPU address, shared
                    // by every bank at $C000; the stub counts the calls.)
                    if let Some(s) = b.symbol(&f.symbol) {
                        calls += p[s as usize] as u64 / 11;
                    }
                    continue;
                }
                for reg in map.main.regions.iter().filter(|x| x.kind == Kind::Code && x.name == f.name) {
                    t_in += (reg.start as u32..reg.end()).map(|a| p[a as usize] as u64).sum::<u64>();
                }
                // Calls: the first instruction's T-states over its cost.
                let first = b.backend.code.iter().zip(&own.code).find_map(|(l, o)| match (&l.item, o) {
                    (zxc_z80::Item::Inst(ins), Some(k)) if *k == i => Some(ins.cost().t.max(1) as u64),
                    _ => None,
                });
                if let (Some(t), Some(s)) = (first, b.symbol(&f.symbol)) {
                    calls += p[s as usize] as u64 / t;
                }
            }
            r.profile = Some((calls, t_in, total));
        }
    }
    // The bank's room.
    let used: u32 = match &b.bank_map {
        Some(bm) => bm.banks.iter().find(|u| u.bank == to).map_or(MARKER, |u| u.used),
        None => MARKER,
    };
    r.bank_free = BANK_SIZE.saturating_sub(used);
    let moving_in = if r.from == Some(to) { 0 } else { r.bytes };
    r.fits = moving_in <= r.bank_free;
    // The planner's checks on the plan with the move made: what they say
    // now that they did not before.
    let hand_srcs: Vec<&str> = b.asm_sources.iter().map(|s| s.text.as_str()).collect();
    let hand = banking::hand_info(m, &hand_srcs, Some(&b.assembly));
    let fresh = |a: Vec<String>, b: Vec<String>| -> Vec<String> { b.into_iter().filter(|x| !a.contains(x)).collect() };
    let errs = |x: Result<(), Vec<String>>| x.err().unwrap_or_default();
    r.blockers.extend(fresh(errs(banking::check_data_refs(m, &b.backend, &own, &before)), errs(banking::check_data_refs(m, &b.backend, &own, &after))));
    if kit {
        r.blockers.extend(fresh(errs(banking::check_paging_calls(m, &before)), errs(banking::check_paging_calls(m, &after))));
    }
    // A callback that uses a pointer it is given would reach the bank
    // instead of the back screen or sprite data: not moved (M10b).
    let cb = fresh(banking::callback_warnings(m, &before, &hand), banking::callback_warnings(m, &after, &hand));
    r.blockers.extend(cb.into_iter().map(|w| w.trim_start_matches("warning: ").to_string()));
    let mut warn = fresh(banking::data_pointer_warnings(m, &b.backend, &own, &before), banking::data_pointer_warnings(m, &b.backend, &own, &after));
    warn.extend(fresh(banking::returned_pointer_warnings(m, &before), banking::returned_pointer_warnings(m, &after)));
    if kit {
        warn.extend(fresh(banking::paged_caller_warnings(m, &before, &hand.safe), banking::paged_caller_warnings(m, &after, &hand.safe)));
        warn.extend(fresh(banking::kit_warnings(m, &b.backend, &own, &before, &hand.safe), banking::kit_warnings(m, &b.backend, &own, &after, &hand.safe)));
    }
    // What automatic placement would have kept in main memory, and why.
    if !r.data {
        let refuse = banking::auto_refusals(m, &hand);
        for &i in &fns {
            if let Some(why) = &refuse[i]
                && !before.functions.contains_key(&m.functions[i].name)
            {
                warn.push(format!("{}: automatic placement keeps it in main memory: {why}", m.functions[i].name));
            }
        }
    }
    r.warnings = warn.into_iter().map(|w| w.trim_start_matches("warning: ").to_string()).collect();
    if to == 7 && !kit {
        r.warnings.push("128 BASIC's editor keeps its workspace in bank 7: return to BASIC only with bank 7 untouched".into());
    }
    // Contention.
    let place = |b: Option<u8>| match b {
        None => "main memory".to_string(),
        Some(k) => format!("bank {k}"),
    };
    let c128 = |b: Option<u8>| b.is_some_and(contended_128);
    let c2a = |b: Option<u8>| b.is_some_and(contended_2a);
    let share = format!("about {:.0} % of the time spent in it (M10b measured {:.1} % on Glimmerwood 2's step)", CONTENDED_SHARE * 100.0, CONTENDED_SHARE * 100.0);
    let verdict = |was: bool, now: bool, machine: &str| match (was, now) {
        (false, true) => format!("{machine}: {} is contended: slower while the screen is drawn ({share})", place(Some(to))),
        (true, false) => format!("{machine}: {} is not contended ({} is): faster, {share}", place(Some(to)), place(r.from)),
        (true, true) => format!("{machine}: contended before and after"),
        (false, false) => format!("{machine}: not contended before or after"),
    };
    if !r.data || r.hot {
        r.contention.push(verdict(c128(r.from), contended_128(to), "128K and +2"));
        r.contention.push(verdict(c2a(r.from), contended_2a(to), "+2A and +3"));
    }
    if let Some((calls, t_in, total)) = r.profile {
        let _ = calls;
        let d = (t_in as f64 * CONTENDED_SHARE) as u64;
        if c128(r.from) != contended_128(to) && total > 0 {
            r.contention.push(format!("from the profile: about {d} T of {total} T ({:.1} %) on the 128K", 100.0 * d as f64 / total as f64));
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_of_lines() {
        assert_eq!(line_label("main:"), Some("main"));
        assert_eq!(line_label("loop    ld a,1"), Some("loop"));
        assert_eq!(line_label("FOO equ 3"), None);
        assert_eq!(line_label("        ld a,1"), None);
        assert_eq!(line_label("; comment"), None);
        assert_eq!(line_label(".local"), None);
    }
}
