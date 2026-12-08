//! Ferrite's debug information: the in-memory model shared by the compilers
//! (producers) and the debugger, the AI tools and zx-unit (readers), and
//! its file form, `.fdbg` (JSON, `"format": "ferrite-debug", "version": 1`).
//!
//! The model follows docs/compilers/DESIGN.md section 7: files with content
//! hashes, a line table of address ranges with statement / prologue-end
//! flags, scopes with address ranges, functions (entry, frame kind,
//! contract, parameters), typed variables with location lists, types, an
//! unwind table, call sites and symbols. Every address is a (page, address)
//! pair ([`Addr`]); page 0 is the flat 64K map, so 128K banks and Next MMU
//! pages need no format change.
//!
//! Queries: [`DebugInfo::line_at`], [`DebugInfo::breakpoints`],
//! [`DebugInfo::function_at`], [`DebugInfo::visible_variables`],
//! [`DebugInfo::read_variable`], [`DebugInfo::format_value`],
//! [`DebugInfo::unwind`].
//!
//! No dependencies besides `zx-romfp` (Float values are shown exactly as
//! the ROM's PRINT shows them); `#![forbid(unsafe_code)]`.

#![forbid(unsafe_code)]

pub mod expr;
pub mod json;
pub mod zxbc;

use json::Json;

pub const FORMAT: &str = "ferrite-debug";
pub const VERSION: i64 = 1;

pub type FileId = u32;
pub type TypeId = u32;
pub type VarId = u32;
pub type ScopeId = u32;

/// A (page, address) pair. Page 0 is the flat 64K address space (the only
/// one used before 128K banking). In JSON an address is the integer
/// `page << 16 | addr`, so flat addresses are plain numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Addr {
    pub page: u16,
    pub addr: u16,
}

impl Addr {
    pub const fn flat(addr: u16) -> Addr {
        Addr { page: 0, addr }
    }
    fn to_json(self) -> Json {
        Json::Int(((self.page as i64) << 16) | self.addr as i64)
    }
    fn from_json(j: &Json) -> Result<Addr, String> {
        let n = j.as_i64().ok_or("address: expected a number")?;
        if !(0..=0xFFFF_FFFF).contains(&n) {
            return Err(format!("address {n} out of range"));
        }
        Ok(Addr { page: (n >> 16) as u16, addr: n as u16 })
    }
    /// Is `a` in `[self, self + len)` (same page)?
    pub fn contains(self, len: u16, a: Addr) -> bool {
        a.page == self.page && a.addr.wrapping_sub(self.addr) < len
    }
}

/// Source language of a file or function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    C,
    Basic,
    Asm,
}

impl Lang {
    pub fn id(self) -> &'static str {
        match self {
            Lang::C => "c",
            Lang::Basic => "basic",
            Lang::Asm => "asm",
        }
    }
    pub fn from_id(s: &str) -> Option<Lang> {
        Some(match s {
            "c" => Lang::C,
            "basic" => Lang::Basic,
            "asm" => Lang::Asm,
            _ => return None,
        })
    }
}

/// FNV-1a, 64 bits: content hashes of files and loaded chunks.
pub fn fnv64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn hex64(h: u64) -> Json {
    Json::Str(format!("{h:016x}"))
}

fn parse_hex64(j: Option<&Json>) -> Result<u64, String> {
    let s = j.and_then(Json::as_str).ok_or("expected a hex hash")?;
    u64::from_str_radix(s, 16).map_err(|_| format!("bad hash {s}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SrcFile {
    /// Project-relative path.
    pub path: String,
    pub lang: Lang,
    /// [`fnv64`] of the content the build saw.
    pub hash: u64,
}

/// A loaded chunk of the build, so a debugger can tell when memory no
/// longer matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub start: Addr,
    pub len: u32,
    pub hash: u64,
}

/// Line-table flags.
pub mod flags {
    /// The first instruction of a source statement: a breakpoint address.
    pub const STMT: u8 = 1;
    /// Parameters are in their homes (function breakpoints stop here).
    pub const PROLOGUE_END: u8 = 2;
    /// The function's exit sequence starts here.
    pub const EPILOGUE: u8 = 4;
}

/// One row of the line table: `len` bytes from `start` belong to a source
/// position. Rows are sorted by address and do not overlap. Line 0 means
/// compiler-generated code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineRow {
    pub start: Addr,
    pub len: u16,
    pub file: FileId,
    pub line: u32,
    pub col: u32,
    pub flags: u8,
    /// Index into `inline_sites` when this code was inlined.
    pub inline: Option<u32>,
}

impl LineRow {
    pub fn is_stmt(&self) -> bool {
        self.flags & flags::STMT != 0
    }
}

/// A call that was inlined: a virtual frame in the call stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSite {
    pub callee: String,
    pub file: FileId,
    pub line: u32,
    pub col: u32,
    pub parent: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Program,
    File,
    Function,
    Block,
}

impl ScopeKind {
    fn id(self) -> &'static str {
        match self {
            ScopeKind::Program => "program",
            ScopeKind::File => "file",
            ScopeKind::Function => "function",
            ScopeKind::Block => "block",
        }
    }
    fn from_id(s: &str) -> Option<ScopeKind> {
        Some(match s {
            "program" => ScopeKind::Program,
            "file" => ScopeKind::File,
            "function" => ScopeKind::Function,
            "block" => ScopeKind::Block,
            _ => return None,
        })
    }
}

/// A lexical scope. Scope 0 is the program (globals). A scope with no
/// ranges covers wherever its parent does (file scopes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub kind: ScopeKind,
    pub parent: Option<ScopeId>,
    pub file: Option<FileId>,
    pub ranges: Vec<(Addr, u16)>,
}

/// Where a function keeps its locals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    /// A static frame at a fixed address (possibly shared with functions
    /// that are never active at the same time).
    Static { base: Addr, size: u16 },
    /// IX is the frame pointer; locals at negative offsets.
    Ix { size: u16 },
    /// SP-relative (tiny frames), or no frame at all.
    Sp { size: u16 },
    /// Hand-written asm: no frame information.
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// Source name (`update`), or the label for asm routines.
    pub name: String,
    /// Assembler symbol (`_update`).
    pub symbol: String,
    pub lang: Lang,
    pub entry: Addr,
    pub ranges: Vec<(Addr, u16)>,
    /// First address with every parameter in its home.
    pub prologue_end: Option<Addr>,
    pub frame: FrameKind,
    /// The `;@` contract text (one line, `clobbers ... cost ...` appended).
    pub contract: Option<String>,
    pub params: Vec<VarId>,
    pub ret: Option<TypeId>,
    pub scope: ScopeId,
    pub file: FileId,
    pub line: u32,
    /// Runtime, Kit and library code: stepping skips it unless asked.
    pub skip: bool,
}

/// Which register a frame offset is relative to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameReg {
    Ix,
    Sp,
}

/// Where a variable's value is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// In memory at a fixed address.
    Static(Addr),
    /// In memory at a frame register plus an offset.
    Frame(FrameReg, i16),
    /// In registers, lowest byte first (`["L", "H"]`, `["E", "D", "L", "H"]`
    /// is not allowed: use the byte order of the value, so DEHL is
    /// `["L", "H", "E", "D"]`).
    Regs(Vec<String>),
    /// A known constant.
    Const(i64),
    /// No location here: shown as "optimised away", never a stale value.
    OptimisedOut,
}

/// A location valid over an address range (`None`: wherever the
/// variable's scope is).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocRange {
    pub range: Option<(Addr, u16)>,
    pub loc: Location,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub ty: TypeId,
    pub scope: ScopeId,
    /// Declaring line (0 if unknown).
    pub line: u32,
    pub param: bool,
    pub locs: Vec<LocRange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: TypeId,
    pub offset: u32,
}

/// One array dimension: `count` elements, the first indexed `lo` (0 in C,
/// 0 or 1 or anything in BASIC).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dim {
    pub lo: i32,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Void,
    /// Integers of 1, 2 or 4 bytes. `name` is the source spelling
    /// (`unsigned int`, `UByte`).
    Int { name: String, size: u8, signed: bool },
    Bool,
    Char { signed: bool },
    /// Fixed 16.16 (32 bits: fraction in the low word).
    Fixed,
    /// The ROM's 5-byte float.
    Float,
    Pointer { to: Option<TypeId> },
    Array { elem: TypeId, dims: Vec<Dim> },
    Struct { name: String, size: u32, fields: Vec<Field>, union: bool },
    Enum { name: String, size: u8, values: Vec<(String, i64)> },
    Function { ret: Option<TypeId>, params: Vec<TypeId> },
    Typedef { name: String, ty: TypeId },
    /// A BASIC string: a heap handle (pointer to `[len:u16][bytes]`, 0 = "").
    BasicString,
    /// A C bit-field (the type of a struct field): bits `bit..bit + bits`
    /// of the little-endian storage unit at the field's offset, whose size
    /// is [`bitfield_unit`] (1, 2 or 4 bytes). `ty` is the declared integer
    /// type (its signedness says how the bits extend).
    BitField { ty: TypeId, bit: u8, bits: u8 },
    /// A BASIC array whose bounds are known at run time (a dynamic
    /// array, or an array parameter, which points at one): its bytes are
    /// a descriptor, `[data:u16][dims:u8]` then `[lo:i16][count:u16]` per
    /// dimension; the elements are at `data` (0: not allocated). `dims`
    /// 0: the number is only in the descriptor (up to [`DYN_DIMS_MAX`]).
    DynArray { elem: TypeId, dims: u8 },
    /// 16.8 fixed point (3 bytes): a fraction byte (1/256), then the
    /// integer part, a 16-bit word: little-endian, the value is the
    /// 24-bit number / 256 (sign-extended when `signed`). The Kit's
    /// actor positions (`;@ field x:i16.8`).
    Fixed8 { signed: bool },
}

/// Dimensions a dynamic array descriptor of unknown rank is read for.
pub const DYN_DIMS_MAX: u8 = 4;

/// The bounds a dynamic array's descriptor bytes give: the elements'
/// address and (lo, count) per dimension (`None`: not allocated).
pub fn dyn_bounds(b: &[u8], dims: u8) -> Option<(u16, Vec<Dim>)> {
    let byte = |i: usize| *b.get(i).unwrap_or(&0);
    let data = byte(0) as u16 | (byte(1) as u16) << 8;
    let n = if dims == 0 { byte(2).min(DYN_DIMS_MAX) } else { dims } as usize;
    if data == 0 || n == 0 {
        return None;
    }
    let ds = (0..n)
        .map(|k| {
            let at = 3 + 4 * k;
            let lo = (byte(at) as u16 | (byte(at + 1) as u16) << 8) as i16 as i32;
            let count = byte(at + 2) as u32 | (byte(at + 3) as u32) << 8;
            Dim { lo, count }
        })
        .collect();
    Some((data, ds))
}

/// The bytes of a bit-field's storage unit: 1 when its bits are within a
/// byte, else 2 or 4.
pub fn bitfield_unit(bit: u8, bits: u8) -> u32 {
    match bit as u32 + bits as u32 {
        0..=8 => 1,
        9..=16 => 2,
        _ => 4,
    }
}

/// The symbol of zxc's far-call return entries (128K banking): eight
/// 8-byte entries, one a bank, that a banked function returns through.
pub const FAR_RETURNS: &str = "__zxc_rets";

/// How to find the caller's frame over an address range: the return
/// address is at `cfa_reg + cfa_off`, and if `ix_saved` is set the
/// caller's IX was pushed at `cfa_reg + ix_saved`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnwindRow {
    pub start: Addr,
    pub len: u16,
    pub cfa_reg: FrameReg,
    pub cfa_off: i16,
    pub ix_saved: Option<i16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSite {
    pub addr: Addr,
    pub ret: Addr,
    /// The called symbol; empty for an indirect call.
    pub callee: String,
    pub file: FileId,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymKind {
    Code,
    Data,
    Const,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub addr: Addr,
    pub kind: SymKind,
    pub ty: Option<TypeId>,
}

/// Registers a debugger reads for queries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Regs {
    pub af: u16,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
}

impl Regs {
    /// An 8-bit register by name (`A`, `L`, `IXH`...).
    pub fn reg8(&self, name: &str) -> Option<u8> {
        let (w, hi) = match name.to_ascii_uppercase().as_str() {
            "A" => (self.af, true),
            "F" => (self.af, false),
            "B" => (self.bc, true),
            "C" => (self.bc, false),
            "D" => (self.de, true),
            "E" => (self.de, false),
            "H" => (self.hl, true),
            "L" => (self.hl, false),
            "IXH" => (self.ix, true),
            "IXL" => (self.ix, false),
            "IYH" => (self.iy, true),
            "IYL" => (self.iy, false),
            _ => return None,
        };
        Some(if hi { (w >> 8) as u8 } else { w as u8 })
    }
}

/// One frame of a call stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackFrame {
    pub pc: u16,
    pub sp: u16,
    pub ix: u16,
    pub function: Option<String>,
    pub file: Option<String>,
    pub line: u32,
    /// False when the frame was found by a heuristic (asm without unwind
    /// information).
    pub exact: bool,
}

/// The whole debug information of one build.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugInfo {
    /// `zxc 0.1.0`.
    pub producer: String,
    /// `debug`, `balanced`, `speed`, `size`, or `asm` for asm-only builds.
    pub profile: String,
    pub cpu: String,
    pub model: String,
    pub chunks: Vec<Chunk>,
    pub files: Vec<SrcFile>,
    pub lines: Vec<LineRow>,
    pub inline_sites: Vec<InlineSite>,
    pub scopes: Vec<Scope>,
    pub functions: Vec<Function>,
    pub variables: Vec<Variable>,
    pub types: Vec<Type>,
    pub unwind: Vec<UnwindRow>,
    pub call_sites: Vec<CallSite>,
    pub symbols: Vec<Symbol>,
}

impl DebugInfo {
    /// An empty build description with the program scope (scope 0).
    pub fn new(producer: &str, profile: &str) -> DebugInfo {
        DebugInfo {
            producer: producer.into(),
            profile: profile.into(),
            cpu: "z80".into(),
            model: "48k".into(),
            scopes: vec![Scope { kind: ScopeKind::Program, parent: None, file: None, ranges: Vec::new() }],
            ..Default::default()
        }
    }

    /// The id of `path`, adding it if new.
    pub fn file(&mut self, path: &str, lang: Lang, content: &[u8]) -> FileId {
        if let Some(i) = self.files.iter().position(|f| f.path == path) {
            return i as FileId;
        }
        self.files.push(SrcFile { path: path.into(), lang, hash: fnv64(content) });
        (self.files.len() - 1) as FileId
    }

    pub fn file_id(&self, path: &str) -> Option<FileId> {
        self.files.iter().position(|f| f.path == path).map(|i| i as FileId)
    }

    /// The id of `t`, adding it unless an equal type exists.
    pub fn add_type(&mut self, t: Type) -> TypeId {
        if let Some(i) = self.types.iter().position(|x| *x == t) {
            return i as TypeId;
        }
        self.types.push(t);
        (self.types.len() - 1) as TypeId
    }

    pub fn add_scope(&mut self, s: Scope) -> ScopeId {
        self.scopes.push(s);
        (self.scopes.len() - 1) as ScopeId
    }

    pub fn add_variable(&mut self, v: Variable) -> VarId {
        self.variables.push(v);
        (self.variables.len() - 1) as VarId
    }

    /// Sort the address-keyed tables (call once after producing).
    pub fn finish(&mut self) {
        self.lines.sort_by_key(|r| r.start);
        self.unwind.sort_by_key(|r| r.start);
        self.call_sites.sort_by_key(|c| c.addr);
        self.symbols.sort_by(|a, b| a.addr.cmp(&b.addr).then_with(|| a.name.cmp(&b.name)));
    }

    // ------------------------------------------------------------ queries

    /// The line-table row covering `a`.
    pub fn line_at(&self, a: Addr) -> Option<&LineRow> {
        let i = self.lines.partition_point(|r| r.start <= a);
        let r = self.lines.get(i.checked_sub(1)?)?;
        r.start.contains(r.len, a).then_some(r)
    }

    /// `file:line` of an address.
    pub fn describe(&self, a: Addr) -> Option<String> {
        let r = self.line_at(a)?;
        Some(format!("{}:{}", self.files.get(r.file as usize)?.path, r.line))
    }

    /// Breakpoint addresses of a source line: every statement start of it
    /// (several when code was duplicated).
    pub fn breakpoints(&self, path: &str, line: u32) -> Vec<Addr> {
        let Some(f) = self.file_id(path) else { return Vec::new() };
        let own: Vec<Addr> = self.lines.iter().filter(|r| r.file == f && r.line == line && r.is_stmt()).map(|r| r.start).collect();
        if !own.is_empty() {
            return own;
        }
        // A line whose code is all an inlined call (`s += sq(i)` with
        // `sq` inlined): the start of each inlined copy called there.
        let mut out: Vec<Addr> = Vec::new();
        for (k, s) in self.inline_sites.iter().enumerate() {
            if s.file != f || s.line != line {
                continue;
            }
            let within = |r: &LineRow| {
                let mut x = r.inline;
                for _ in 0..64 {
                    match x {
                        Some(i) if i as usize == k => return true,
                        Some(i) => x = self.inline_sites.get(i as usize).and_then(|s| s.parent),
                        None => return false,
                    }
                }
                false
            };
            if let Some(a) = self.lines.iter().filter(|r| r.is_stmt() && within(r)).map(|r| r.start).min_by_key(|a| (a.page, a.addr))
                && !out.contains(&a)
            {
                out.push(a);
            }
        }
        out
    }

    /// Every statement start, in address order.
    pub fn statement_starts(&self) -> Vec<Addr> {
        self.lines.iter().filter(|r| r.is_stmt()).map(|r| r.start).collect()
    }

    pub fn function_at(&self, a: Addr) -> Option<&Function> {
        self.functions.iter().find(|f| f.ranges.iter().any(|&(s, n)| s.contains(n, a)))
    }

    pub fn function(&self, name: &str) -> Option<&Function> {
        self.functions.iter().find(|f| f.name == name || f.symbol == name)
    }

    /// A profile for the compiler (zxc's PGO, `zxc_ir::passes::pgo`):
    /// T-states per function and per source line from the T-states spent
    /// at each address (64K entries, flat addresses). Inclusive through
    /// inlining: code inlined from a call counts for the call's line and
    /// for the inlined function as well as for its own line, so a profile
    /// taken from an inlined build still says which calls are hot.
    /// Sorted, so the same run gives the same file.
    pub fn compiler_profile(&self, t_at: &[u64]) -> String {
        use std::collections::BTreeMap;
        let mut lines: BTreeMap<(String, u32), u64> = BTreeMap::new();
        let mut funcs: BTreeMap<String, u64> = BTreeMap::new();
        let mut total = 0u64;
        let path = |f: FileId| self.files.get(f as usize).map_or("", |x| x.path.as_str()).to_string();
        for (pc, &t) in t_at.iter().enumerate().take(65536) {
            if t == 0 {
                continue;
            }
            total += t;
            let a = Addr::flat(pc as u16);
            if let Some(f) = self.function_at(a) {
                *funcs.entry(f.name.clone()).or_default() += t;
            }
            let Some(r) = self.line_at(a).filter(|r| r.line != 0) else { continue };
            *lines.entry((path(r.file), r.line)).or_default() += t;
            let mut site = r.inline;
            let mut guard = 0;
            while let Some(k) = site
                && guard < 64
            {
                let Some(s) = self.inline_sites.get(k as usize) else { break };
                *funcs.entry(s.callee.clone()).or_default() += t;
                *lines.entry((path(s.file), s.line)).or_default() += t;
                site = s.parent;
                guard += 1;
            }
        }
        let mut s = format!("# zxc profile 1\n# T-states measured on the emulator (inclusive through inlining)\ntotal {total}\n");
        let mut fv: Vec<(String, u64)> = funcs.into_iter().collect();
        fv.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (n, t) in fv {
            s += &format!("fn {n} {t}\n");
        }
        let mut lv: Vec<((String, u32), u64)> = lines.into_iter().collect();
        lv.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for ((f, l), t) in lv {
            s += &format!("line {f} {l} {t}\n");
        }
        s
    }

    pub fn symbol(&self, name: &str) -> Option<&Symbol> {
        self.symbols.iter().find(|s| s.name == name)
    }

    /// Scopes containing `a`, innermost first, ending with the program.
    pub fn scopes_at(&self, a: Addr) -> Vec<ScopeId> {
        // The innermost scope is the deepest one whose ranges contain `a`.
        let depth = |mut s: ScopeId| {
            let mut d = 0;
            while let Some(p) = self.scopes[s as usize].parent {
                s = p;
                d += 1;
            }
            d
        };
        let mut best: Option<ScopeId> = None;
        for (i, sc) in self.scopes.iter().enumerate() {
            if !sc.ranges.is_empty()
                && sc.ranges.iter().any(|&(st, n)| st.contains(n, a))
                && best.is_none_or(|b| depth(i as ScopeId) > depth(b))
            {
                best = Some(i as ScopeId);
            }
        }
        let mut out = Vec::new();
        let mut s = best.unwrap_or(0);
        loop {
            out.push(s);
            match self.scopes[s as usize].parent {
                Some(p) => s = p,
                None => break,
            }
        }
        if !out.contains(&0) {
            out.push(0);
        }
        out
    }

    /// The location of a variable at `a` (`OptimisedOut` if none of its
    /// ranges covers `a`).
    pub fn location(&self, v: VarId, a: Addr) -> Location {
        let var = &self.variables[v as usize];
        for l in &var.locs {
            match l.range {
                Some((s, n)) if s.contains(n, a) => return l.loc.clone(),
                None => return l.loc.clone(),
                _ => {}
            }
        }
        Location::OptimisedOut
    }

    /// Variables visible at `a`, innermost scope first (an inner variable
    /// hides an outer one of the same name), with their locations.
    pub fn visible_variables(&self, a: Addr) -> Vec<(VarId, Location)> {
        let mut out: Vec<(VarId, Location)> = Vec::new();
        let chain = self.scopes_at(a);
        // File scopes (static globals) are visible under their file's
        // functions; treat every file scope as visible (names rarely clash).
        let mut scopes = chain.clone();
        for (i, s) in self.scopes.iter().enumerate() {
            if s.kind == ScopeKind::File && !scopes.contains(&(i as ScopeId)) {
                scopes.push(i as ScopeId);
            }
        }
        for s in scopes {
            for (i, v) in self.variables.iter().enumerate() {
                if v.scope == s && !out.iter().any(|(o, _)| self.variables[*o as usize].name == v.name) {
                    out.push((i as VarId, self.location(i as VarId, a)));
                }
            }
        }
        out
    }

    /// A variable visible at `a` by name.
    pub fn variable_at(&self, name: &str, a: Addr) -> Option<VarId> {
        self.visible_variables(a).into_iter().map(|(v, _)| v).find(|&v| self.variables[v as usize].name == name)
    }

    /// Size in bytes of a type.
    pub fn size_of(&self, t: TypeId) -> u32 {
        match &self.types[t as usize] {
            Type::Void => 0,
            Type::Int { size, .. } => *size as u32,
            Type::Bool | Type::Char { .. } => 1,
            Type::Fixed => 4,
            Type::Float => 5,
            Type::Pointer { .. } | Type::BasicString => 2,
            Type::Array { elem, dims } => self.size_of(*elem) * dims.iter().map(|d| d.count).product::<u32>(),
            Type::Struct { size, .. } => *size,
            Type::Enum { size, .. } => *size as u32,
            Type::Function { .. } => 0,
            Type::Typedef { ty, .. } => self.size_of(*ty),
            Type::BitField { bit, bits, .. } => bitfield_unit(*bit, *bits),
            Type::DynArray { dims, .. } => 3 + 4 * (if *dims == 0 { DYN_DIMS_MAX } else { *dims }) as u32,
            Type::Fixed8 { .. } => 3,
        }
    }

    /// The value of a bit-field from the bytes of its storage unit:
    /// (value, signed), the bits extended by the declared type's
    /// signedness.
    pub fn bitfield_value(&self, declared: TypeId, bit: u8, bits: u8, b: &[u8]) -> (i64, bool) {
        let n = bitfield_unit(bit, bits) as usize;
        let raw = (0..n).fold(0u64, |acc, i| acc | (*b.get(i).unwrap_or(&0) as u64) << (8 * i));
        let w = (bits as u32).clamp(1, 32);
        let v = (raw >> bit) & ((1u64 << w) - 1);
        let signed = self.is_signed(declared);
        if signed && v >> (w - 1) & 1 == 1 { ((v as i64) - (1i64 << w), true) } else { (v as i64, signed) }
    }

    /// Is this (integer) type signed?
    fn is_signed(&self, t: TypeId) -> bool {
        match self.types.get(t as usize) {
            Some(Type::Int { signed, .. } | Type::Char { signed }) => *signed,
            Some(Type::Enum { .. }) => true,
            Some(Type::Typedef { ty, .. }) => self.is_signed(*ty),
            _ => false,
        }
    }

    /// The bytes of a variable at the current PC, read from registers and
    /// memory. `None` when optimised away.
    pub fn read_variable(&self, v: VarId, regs: &Regs, mem: &dyn Fn(u16) -> u8) -> Option<Vec<u8>> {
        let var = &self.variables[v as usize];
        let size = self.size_of(var.ty).min(4096);
        let from = |base: u16| (0..size).map(|i| mem(base.wrapping_add(i as u16))).collect::<Vec<u8>>();
        match self.location(v, Addr::flat(regs.pc)) {
            Location::Static(a) => Some(from(a.addr)),
            Location::Frame(FrameReg::Ix, d) => Some(from(regs.ix.wrapping_add(d as u16))),
            Location::Frame(FrameReg::Sp, d) => Some(from(regs.sp.wrapping_add(d as u16))),
            Location::Regs(names) => names.iter().map(|n| regs.reg8(n)).collect(),
            Location::Const(c) => Some((0..size).map(|i| (c >> (8 * i.min(7))) as u8).collect()),
            Location::OptimisedOut => None,
        }
    }

    /// [`DebugInfo::read_variable`] in an outer frame of a backtrace
    /// (from [`DebugInfo::unwind`]): only PC, SP and IX of `regs` are known
    /// there, so a variable held in registers reads as optimised out.
    pub fn read_outer_variable(&self, v: VarId, regs: &Regs, mem: &dyn Fn(u16) -> u8) -> Option<Vec<u8>> {
        if matches!(self.location(v, Addr::flat(regs.pc)), Location::Regs(_)) {
            return None;
        }
        self.read_variable(v, regs, mem)
    }

    /// A value of type `t` for people: integers in decimal, chars with
    /// their character, pointers in hex, arrays and structs expanded (up to
    /// 16 elements), enums by name, Floats as PRINT shows them.
    pub fn format_value(&self, t: TypeId, bytes: &[u8]) -> String {
        self.format_depth(t, bytes, 0)
    }

    /// [`DebugInfo::format_value`], reading memory through `mem` where
    /// the value points: a BASIC String shows its text (quoted, up to 64
    /// characters; `""` for the empty handle 0).
    pub fn format_value_in(&self, t: TypeId, bytes: &[u8], mem: &dyn Fn(u16) -> u8) -> String {
        if let Some(Type::DynArray { elem, dims }) = self.types.get(t as usize) {
            // The elements, read where the descriptor points.
            let Some((data, ds)) = dyn_bounds(bytes, *dims) else { return "(not allocated)".into() };
            let n = (self.size_of(*elem) * ds.iter().map(|d| d.count).product::<u32>()).min(4096);
            let elems: Vec<u8> = (0..n).map(|i| mem(data.wrapping_add(i as u16))).collect();
            let mut tmp = self.clone();
            let id = tmp.add_type(Type::Array { elem: *elem, dims: ds });
            if self.types.get(*elem as usize) == Some(&Type::BasicString) {
                return tmp.format_strings(id, &elems, mem);
            }
            return tmp.format_value(id, &elems);
        }
        if self.types.get(t as usize) != Some(&Type::BasicString) {
            return self.format_value(t, bytes);
        }
        let h = *bytes.first().unwrap_or(&0) as u16 | (*bytes.get(1).unwrap_or(&0) as u16) << 8;
        if h == 0 {
            return "\"\"".into();
        }
        let n = mem(h) as u16 | (mem(h.wrapping_add(1)) as u16) << 8;
        let mut s = String::from("\"");
        for i in 0..n.min(64) {
            match mem(h.wrapping_add(2 + i)) {
                b'"' => s.push_str("\"\""),
                c @ 32..=126 => s.push(c as char),
                c => s.push_str(&format!("\\#{c:03}")),
            }
        }
        s.push('"');
        if n > 64 {
            s.push_str(&format!("... ({n} characters)"));
        }
        s
    }

    /// An array of BASIC Strings, each shown with its text.
    fn format_strings(&self, t: TypeId, b: &[u8], mem: &dyn Fn(u16) -> u8) -> String {
        let Some(Type::Array { elem, dims }) = self.types.get(t as usize) else { return self.format_value(t, b) };
        let n: u32 = dims.iter().map(|d| d.count).product();
        let mut parts: Vec<String> = (0..n.min(16) as usize).map(|i| self.format_value_in(*elem, b.get(2 * i..).unwrap_or(&[]), mem)).collect();
        if n > 16 {
            parts.push("...".into());
        }
        format!("[{}]", parts.join(", "))
    }

    fn format_depth(&self, t: TypeId, b: &[u8], depth: usize) -> String {
        let le = |n: usize| (0..n.min(8)).fold(0u64, |acc, i| acc | (*b.get(i).unwrap_or(&0) as u64) << (8 * i));
        match &self.types[t as usize] {
            Type::Void => "void".into(),
            Type::Int { size, signed, .. } => {
                let raw = le(*size as usize);
                let bits = 8 * *size as u32;
                if *signed {
                    let shift = 64 - bits;
                    (((raw << shift) as i64) >> shift).to_string()
                } else {
                    raw.to_string()
                }
            }
            Type::Bool => if le(1) != 0 { "true" } else { "false" }.into(),
            Type::Char { signed } => {
                let c = le(1) as u8;
                let n = if *signed { (c as i8) as i64 } else { c as i64 };
                if (32..127).contains(&c) { format!("{n} '{}'", c as char) } else { n.to_string() }
            }
            Type::Fixed => {
                let raw = le(4) as u32 as i32;
                fixed_text(raw)
            }
            Type::Fixed8 { signed } => fixed8_text(le(3) as u32, *signed),
            Type::Float => {
                let mut f = [0u8; 5];
                for (i, x) in f.iter_mut().enumerate() {
                    *x = *b.get(i).unwrap_or(&0);
                }
                String::from_utf8_lossy(&zx_romfp::print_fp(f)).into_owned()
            }
            Type::Pointer { .. } | Type::BasicString | Type::Function { .. } => format!("${:04X}", le(2)),
            Type::Array { elem, dims } => {
                let es = self.size_of(*elem) as usize;
                let n = dims.first().map_or(0, |d| d.count as usize);
                if depth > 3 || es == 0 {
                    return "[...]".into();
                }
                // An inner dimension is an array of the remaining dims.
                let sub: Vec<Dim> = dims[1..].to_vec();
                let stride = es * sub.iter().map(|d| d.count as usize).product::<usize>();
                let mut parts = Vec::new();
                for i in 0..n.min(16) {
                    let s = &b[(i * stride).min(b.len())..((i + 1) * stride).min(b.len())];
                    if sub.is_empty() {
                        parts.push(self.format_depth(*elem, s, depth + 1));
                    } else {
                        let inner = Type::Array { elem: *elem, dims: sub.clone() };
                        let mut tmp = self.clone();
                        let id = tmp.add_type(inner);
                        parts.push(tmp.format_depth(id, s, depth + 1));
                    }
                }
                if n > 16 {
                    parts.push("...".into());
                }
                format!("[{}]", parts.join(", "))
            }
            Type::Struct { fields, .. } => {
                if depth > 3 {
                    return "{...}".into();
                }
                // (`_pad12`: the gaps of a generated BASIC TYPE.)
                let pad = |n: &str| n.strip_prefix("_pad").is_some_and(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()));
                let parts: Vec<String> = fields
                    .iter()
                    .filter(|f| !pad(&f.name))
                    .map(|f| {
                        let o = (f.offset as usize).min(b.len());
                        format!("{} = {}", f.name, self.format_depth(f.ty, &b[o..], depth + 1))
                    })
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
            Type::Enum { size, values, .. } => {
                let raw = le(*size as usize);
                let shift = 64 - 8 * *size as u32;
                let v = ((raw << shift) as i64) >> shift;
                values.iter().find(|(_, x)| *x == v).map_or_else(|| v.to_string(), |(n, _)| n.clone())
            }
            Type::Typedef { ty, .. } => self.format_depth(*ty, b, depth),
            Type::DynArray { dims, .. } => match dyn_bounds(b, *dims) {
                None => "(not allocated)".into(),
                Some((data, ds)) => {
                    let b: Vec<String> = ds.iter().map(|d| format!("{} TO {}", d.lo, d.lo + d.count as i32 - 1)).collect();
                    format!("({}) at ${data:04X}", b.join(", "))
                }
            },
            Type::BitField { ty, bit, bits } => {
                let (v, _) = self.bitfield_value(*ty, *bit, *bits, b);
                // The declared type shows it (bool, enum names); its own
                // bytes are the value, little-endian.
                let size = self.size_of(*ty).clamp(1, 8) as usize;
                let bytes: Vec<u8> = (0..size).map(|i| (v >> (8 * i)) as u8).collect();
                self.format_depth(*ty, &bytes, depth)
            }
        }
    }

    /// The call stack at the current registers: frame 0 is where the CPU
    /// is. Uses the unwind table where it covers the PC; elsewhere (asm
    /// without information) the nearest stack word that follows a known
    /// call site, marked as not exact.
    ///
    /// 128K banking (zxc M8): a banked function returns to its caller
    /// through the far-call return entries (`__zxc_rets`, 8 bytes a
    /// bank), which the trampoline put on the stack above the caller's
    /// own return address; the unwinder steps over them (M10b).
    pub fn unwind(&self, regs: &Regs, mem: &dyn Fn(u16) -> u8) -> Vec<StackFrame> {
        let word = |a: u16| mem(a) as u16 | (mem(a.wrapping_add(1)) as u16) << 8;
        let rets = self.symbol(FAR_RETURNS).map(|s| s.addr.addr);
        let mut out = Vec::new();
        let (mut pc, mut sp, mut ix) = (regs.pc, regs.sp, regs.ix);
        let mut exact = true;
        for _ in 0..64 {
            let a = Addr::flat(pc);
            let f = self.function_at(a);
            let row = self.line_at(a);
            let mut file = row.and_then(|r| self.files.get(r.file as usize)).map(|f| f.path.clone());
            let mut line = row.map_or(0, |r| r.line);
            // Inlined routines: a frame each, at the same PC.
            let mut site = row.and_then(|r| r.inline);
            while let Some(k) = site {
                let Some(s) = self.inline_sites.get(k as usize) else { break };
                out.push(StackFrame { pc, sp, ix, function: Some(s.callee.clone()), file: file.take(), line, exact });
                file = self.files.get(s.file as usize).map(|f| f.path.clone());
                line = s.line;
                site = s.parent;
            }
            out.push(StackFrame { pc, sp, ix, function: f.map(|f| f.name.clone()), file, line, exact });
            let Some(f) = f else { break };
            if f.name == "main" || f.symbol == "_main" {
                break;
            }
            let urow = self.unwind.iter().find(|u| u.start.contains(u.len, a));
            let ret_at = if let Some(u) = urow {
                let base = match u.cfa_reg {
                    FrameReg::Sp => sp,
                    FrameReg::Ix => ix,
                };
                if let Some(o) = u.ix_saved {
                    ix = word(base.wrapping_add(o as u16));
                }
                base.wrapping_add(u.cfa_off as u16)
            } else {
                // Heuristic: the first stack word that is the return
                // address of a known call site.
                exact = false;
                let mut found = None;
                for k in 0..32u16 {
                    let at = sp.wrapping_add(2 * k);
                    let r = word(at);
                    if self.call_sites.iter().any(|c| c.ret.addr == r) {
                        found = Some(at);
                        break;
                    }
                }
                match found {
                    Some(at) => at,
                    None => break,
                }
            };
            pc = word(ret_at);
            sp = ret_at.wrapping_add(2);
            if let Some(r) = rets
                && pc.wrapping_sub(r) < 8 * 8
            {
                // A far return entry: the caller's return address is next.
                pc = word(sp);
                sp = sp.wrapping_add(2);
            }
        }
        out
    }

    // ------------------------------------------------------------ file form

    pub fn to_json(&self) -> String {
        let range = |(s, n): (Addr, u16)| Json::Arr(vec![s.to_json(), n.into()]);
        let ranges = |v: &[(Addr, u16)]| Json::Arr(v.iter().map(|&r| range(r)).collect());
        let mut j = Json::obj()
            .with("format", FORMAT)
            .with("version", VERSION)
            .with("producer", self.producer.as_str())
            .with("profile", self.profile.as_str())
            .with("cpu", self.cpu.as_str())
            .with("model", self.model.as_str());
        j = j.with(
            "chunks",
            Json::Arr(
                self.chunks
                    .iter()
                    .map(|c| Json::obj().with("start", c.start.to_json()).with("len", c.len).with("hash", hex64(c.hash)))
                    .collect(),
            ),
        );
        j = j.with(
            "files",
            Json::Arr(
                self.files
                    .iter()
                    .map(|f| Json::obj().with("path", f.path.as_str()).with("lang", f.lang.id()).with("hash", hex64(f.hash)))
                    .collect(),
            ),
        );
        // [start, len, file, line, col, flags(, inline)]
        j = j.with(
            "lines",
            Json::Arr(
                self.lines
                    .iter()
                    .map(|r| {
                        let mut v = vec![r.start.to_json(), r.len.into(), r.file.into(), r.line.into(), r.col.into(), r.flags.into()];
                        if let Some(i) = r.inline {
                            v.push(i.into());
                        }
                        Json::Arr(v)
                    })
                    .collect(),
            ),
        );
        j = j.with(
            "inline_sites",
            Json::Arr(
                self.inline_sites
                    .iter()
                    .map(|s| {
                        Json::obj()
                            .with("callee", s.callee.as_str())
                            .with("file", s.file)
                            .with("line", s.line)
                            .with("col", s.col)
                            .with_opt("parent", s.parent)
                    })
                    .collect(),
            ),
        );
        j = j.with(
            "scopes",
            Json::Arr(
                self.scopes
                    .iter()
                    .map(|s| {
                        Json::obj()
                            .with("kind", s.kind.id())
                            .with_opt("parent", s.parent)
                            .with_opt("file", s.file)
                            .with("ranges", ranges(&s.ranges))
                    })
                    .collect(),
            ),
        );
        j = j.with(
            "functions",
            Json::Arr(
                self.functions
                    .iter()
                    .map(|f| {
                        let frame = match f.frame {
                            FrameKind::Static { base, size } => {
                                Json::obj().with("kind", "static").with("base", base.to_json()).with("size", size)
                            }
                            FrameKind::Ix { size } => Json::obj().with("kind", "ix").with("size", size),
                            FrameKind::Sp { size } => Json::obj().with("kind", "sp").with("size", size),
                            FrameKind::None => Json::obj().with("kind", "none"),
                        };
                        Json::obj()
                            .with("name", f.name.as_str())
                            .with("symbol", f.symbol.as_str())
                            .with("lang", f.lang.id())
                            .with("entry", f.entry.to_json())
                            .with("ranges", ranges(&f.ranges))
                            .with_opt("prologue_end", f.prologue_end.map(Addr::to_json))
                            .with("frame", frame)
                            .with_opt("contract", f.contract.clone())
                            .with("params", f.params.clone())
                            .with_opt("ret", f.ret)
                            .with("scope", f.scope)
                            .with("file", f.file)
                            .with("line", f.line)
                            .with("skip", f.skip)
                    })
                    .collect(),
            ),
        );
        j = j.with(
            "variables",
            Json::Arr(
                self.variables
                    .iter()
                    .map(|v| {
                        let locs: Vec<Json> = v
                            .locs
                            .iter()
                            .map(|l| {
                                Json::obj().with_opt("range", l.range.map(range)).with("loc", location_json(&l.loc))
                            })
                            .collect();
                        Json::obj()
                            .with("name", v.name.as_str())
                            .with("type", v.ty)
                            .with("scope", v.scope)
                            .with("line", v.line)
                            .with("param", v.param)
                            .with("locs", Json::Arr(locs))
                    })
                    .collect(),
            ),
        );
        j = j.with("types", Json::Arr(self.types.iter().map(type_json).collect()));
        j = j.with(
            "unwind",
            Json::Arr(
                self.unwind
                    .iter()
                    .map(|u| {
                        let mut v = vec![u.start.to_json(), u.len.into(), frame_reg_id(u.cfa_reg).into(), (u.cfa_off as i64).into()];
                        if let Some(o) = u.ix_saved {
                            v.push((o as i64).into());
                        }
                        Json::Arr(v)
                    })
                    .collect(),
            ),
        );
        j = j.with(
            "call_sites",
            Json::Arr(
                self.call_sites
                    .iter()
                    .map(|c| {
                        Json::Arr(vec![
                            c.addr.to_json(),
                            c.ret.to_json(),
                            c.callee.as_str().into(),
                            c.file.into(),
                            c.line.into(),
                        ])
                    })
                    .collect(),
            ),
        );
        j = j.with(
            "symbols",
            Json::Arr(
                self.symbols
                    .iter()
                    .map(|s| {
                        let kind = match s.kind {
                            SymKind::Code => "code",
                            SymKind::Data => "data",
                            SymKind::Const => "const",
                        };
                        let mut v = vec![s.name.as_str().into(), s.addr.to_json(), kind.into()];
                        if let Some(t) = s.ty {
                            v.push(t.into());
                        }
                        Json::Arr(v)
                    })
                    .collect(),
            ),
        );
        j.to_text()
    }

    pub fn from_json(text: &str) -> Result<DebugInfo, String> {
        let j = Json::parse(text)?;
        if j.get("format").and_then(Json::as_str) != Some(FORMAT) {
            return Err("not a ferrite-debug file".into());
        }
        let version = j.get("version").and_then(Json::as_i64).unwrap_or(0);
        if version != VERSION {
            return Err(format!("unsupported ferrite-debug version {version}"));
        }
        let s = |k: &str| j.get(k).and_then(Json::as_str).unwrap_or("").to_string();
        let arr = |k: &str| j.get(k).and_then(Json::as_arr).unwrap_or(&[]);
        let mut d = DebugInfo {
            producer: s("producer"),
            profile: s("profile"),
            cpu: s("cpu"),
            model: s("model"),
            ..Default::default()
        };
        for c in arr("chunks") {
            d.chunks.push(Chunk {
                start: Addr::from_json(c.get("start").ok_or("chunk: start")?)?,
                len: int(c.get("len"))? as u32,
                hash: parse_hex64(c.get("hash"))?,
            });
        }
        for f in arr("files") {
            d.files.push(SrcFile {
                path: f.get("path").and_then(Json::as_str).ok_or("file: path")?.into(),
                lang: f.get("lang").and_then(Json::as_str).and_then(Lang::from_id).ok_or("file: lang")?,
                hash: parse_hex64(f.get("hash"))?,
            });
        }
        for r in arr("lines") {
            let v = r.as_arr().ok_or("line row: expected an array")?;
            if v.len() < 6 {
                return Err("line row: too short".into());
            }
            d.lines.push(LineRow {
                start: Addr::from_json(&v[0])?,
                len: int(Some(&v[1]))? as u16,
                file: int(Some(&v[2]))? as u32,
                line: int(Some(&v[3]))? as u32,
                col: int(Some(&v[4]))? as u32,
                flags: int(Some(&v[5]))? as u8,
                inline: v.get(6).map(|x| int(Some(x))).transpose()?.map(|n| n as u32),
            });
        }
        for s in arr("inline_sites") {
            d.inline_sites.push(InlineSite {
                callee: s.get("callee").and_then(Json::as_str).unwrap_or("").into(),
                file: int(s.get("file"))? as u32,
                line: int(s.get("line"))? as u32,
                col: int(s.get("col"))? as u32,
                parent: s.get("parent").map(|x| int(Some(x))).transpose()?.map(|n| n as u32),
            });
        }
        for s in arr("scopes") {
            d.scopes.push(Scope {
                kind: s.get("kind").and_then(Json::as_str).and_then(ScopeKind::from_id).ok_or("scope: kind")?,
                parent: s.get("parent").map(|x| int(Some(x))).transpose()?.map(|n| n as u32),
                file: s.get("file").map(|x| int(Some(x))).transpose()?.map(|n| n as u32),
                ranges: parse_ranges(s.get("ranges"))?,
            });
        }
        for f in arr("functions") {
            let fr = f.get("frame").ok_or("function: frame")?;
            let size = fr.get("size").and_then(Json::as_i64).unwrap_or(0) as u16;
            let frame = match fr.get("kind").and_then(Json::as_str) {
                Some("static") => FrameKind::Static { base: Addr::from_json(fr.get("base").ok_or("frame: base")?)?, size },
                Some("ix") => FrameKind::Ix { size },
                Some("sp") => FrameKind::Sp { size },
                _ => FrameKind::None,
            };
            d.functions.push(Function {
                name: f.get("name").and_then(Json::as_str).ok_or("function: name")?.into(),
                symbol: f.get("symbol").and_then(Json::as_str).unwrap_or("").into(),
                lang: f.get("lang").and_then(Json::as_str).and_then(Lang::from_id).unwrap_or(Lang::Asm),
                entry: Addr::from_json(f.get("entry").ok_or("function: entry")?)?,
                ranges: parse_ranges(f.get("ranges"))?,
                prologue_end: f.get("prologue_end").map(Addr::from_json).transpose()?,
                frame,
                contract: f.get("contract").and_then(Json::as_str).map(String::from),
                params: f
                    .get("params")
                    .and_then(Json::as_arr)
                    .unwrap_or(&[])
                    .iter()
                    .map(|x| int(Some(x)).map(|n| n as u32))
                    .collect::<Result<_, _>>()?,
                ret: f.get("ret").map(|x| int(Some(x))).transpose()?.map(|n| n as u32),
                scope: int(f.get("scope"))? as u32,
                file: int(f.get("file"))? as u32,
                line: int(f.get("line"))? as u32,
                skip: f.get("skip").and_then(Json::as_bool).unwrap_or(false),
            });
        }
        for v in arr("variables") {
            let mut locs = Vec::new();
            for l in v.get("locs").and_then(Json::as_arr).unwrap_or(&[]) {
                let range = match l.get("range") {
                    Some(r) => Some(parse_range(r)?),
                    None => None,
                };
                locs.push(LocRange { range, loc: parse_location(l.get("loc").ok_or("loc")?)? });
            }
            d.variables.push(Variable {
                name: v.get("name").and_then(Json::as_str).ok_or("variable: name")?.into(),
                ty: int(v.get("type"))? as u32,
                scope: int(v.get("scope"))? as u32,
                line: int(v.get("line"))? as u32,
                param: v.get("param").and_then(Json::as_bool).unwrap_or(false),
                locs,
            });
        }
        for t in arr("types") {
            d.types.push(parse_type(t)?);
        }
        for u in arr("unwind") {
            let v = u.as_arr().ok_or("unwind row")?;
            if v.len() < 4 {
                return Err("unwind row: too short".into());
            }
            d.unwind.push(UnwindRow {
                start: Addr::from_json(&v[0])?,
                len: int(Some(&v[1]))? as u16,
                cfa_reg: parse_frame_reg(v[2].as_str())?,
                cfa_off: int(Some(&v[3]))? as i16,
                ix_saved: v.get(4).map(|x| int(Some(x))).transpose()?.map(|n| n as i16),
            });
        }
        for c in arr("call_sites") {
            let v = c.as_arr().ok_or("call site")?;
            if v.len() < 5 {
                return Err("call site: too short".into());
            }
            d.call_sites.push(CallSite {
                addr: Addr::from_json(&v[0])?,
                ret: Addr::from_json(&v[1])?,
                callee: v[2].as_str().unwrap_or("").into(),
                file: int(Some(&v[3]))? as u32,
                line: int(Some(&v[4]))? as u32,
            });
        }
        for s in arr("symbols") {
            let v = s.as_arr().ok_or("symbol")?;
            if v.len() < 3 {
                return Err("symbol: too short".into());
            }
            d.symbols.push(Symbol {
                name: v[0].as_str().ok_or("symbol: name")?.into(),
                addr: Addr::from_json(&v[1])?,
                kind: match v[2].as_str() {
                    Some("code") => SymKind::Code,
                    Some("data") => SymKind::Data,
                    _ => SymKind::Const,
                },
                ty: v.get(3).map(|x| int(Some(x))).transpose()?.map(|n| n as u32),
            });
        }
        // References must stay inside the tables.
        let nt = d.types.len() as u32;
        let ns = d.scopes.len() as u32;
        let nf = d.files.len() as u32;
        if d.variables.iter().any(|v| v.ty >= nt || v.scope >= ns)
            || d.lines.iter().any(|r| r.file >= nf)
            || d.functions.iter().any(|f| f.scope >= ns || f.params.iter().any(|&p| p as usize >= d.variables.len()))
        {
            return Err("a reference points outside its table".into());
        }
        Ok(d)
    }
}

fn int(j: Option<&Json>) -> Result<i64, String> {
    j.and_then(Json::as_i64).ok_or_else(|| "expected a number".to_string())
}

fn parse_range(j: &Json) -> Result<(Addr, u16), String> {
    let v = j.as_arr().ok_or("range: expected [start, len]")?;
    if v.len() != 2 {
        return Err("range: expected [start, len]".into());
    }
    Ok((Addr::from_json(&v[0])?, int(Some(&v[1]))? as u16))
}

fn parse_ranges(j: Option<&Json>) -> Result<Vec<(Addr, u16)>, String> {
    j.and_then(Json::as_arr).unwrap_or(&[]).iter().map(parse_range).collect()
}

fn frame_reg_id(r: FrameReg) -> &'static str {
    match r {
        FrameReg::Ix => "ix",
        FrameReg::Sp => "sp",
    }
}

fn parse_frame_reg(s: Option<&str>) -> Result<FrameReg, String> {
    match s {
        Some("ix") => Ok(FrameReg::Ix),
        Some("sp") => Ok(FrameReg::Sp),
        _ => Err("expected ix or sp".into()),
    }
}

fn location_json(l: &Location) -> Json {
    match l {
        Location::Static(a) => Json::obj().with("static", a.to_json()),
        Location::Frame(r, o) => Json::obj().with("frame", frame_reg_id(*r)).with("off", *o as i64),
        Location::Regs(v) => Json::obj().with("regs", v.iter().map(|s| s.as_str()).collect::<Vec<_>>()),
        Location::Const(c) => Json::obj().with("const", *c),
        Location::OptimisedOut => Json::Str("optimised-out".into()),
    }
}

fn parse_location(j: &Json) -> Result<Location, String> {
    if j.as_str() == Some("optimised-out") {
        return Ok(Location::OptimisedOut);
    }
    if let Some(a) = j.get("static") {
        return Ok(Location::Static(Addr::from_json(a)?));
    }
    if let Some(r) = j.get("frame") {
        return Ok(Location::Frame(parse_frame_reg(r.as_str())?, int(j.get("off"))? as i16));
    }
    if let Some(r) = j.get("regs").and_then(Json::as_arr) {
        return Ok(Location::Regs(r.iter().map(|x| x.as_str().unwrap_or("?").to_string()).collect()));
    }
    if let Some(c) = j.get("const") {
        return Ok(Location::Const(int(Some(c))?));
    }
    Err("unknown location".into())
}

/// A type in the file form's JSON (also used by the IR's text form).
pub fn type_json(t: &Type) -> Json {
    let o = Json::obj();
    match t {
        Type::Void => o.with("kind", "void"),
        Type::Int { name, size, signed } => {
            o.with("kind", "int").with("name", name.as_str()).with("size", *size).with("signed", *signed)
        }
        Type::Bool => o.with("kind", "bool"),
        Type::Char { signed } => o.with("kind", "char").with("signed", *signed),
        Type::Fixed => o.with("kind", "fixed"),
        Type::Float => o.with("kind", "float"),
        Type::Pointer { to } => o.with("kind", "pointer").with_opt("to", *to),
        Type::Array { elem, dims } => o.with("kind", "array").with("elem", *elem).with(
            "dims",
            Json::Arr(dims.iter().map(|d| Json::Arr(vec![d.lo.into(), d.count.into()])).collect()),
        ),
        Type::Struct { name, size, fields, union } => o
            .with("kind", if *union { "union" } else { "struct" })
            .with("name", name.as_str())
            .with("size", *size)
            .with(
                "fields",
                Json::Arr(
                    fields
                        .iter()
                        .map(|f| Json::Arr(vec![f.name.as_str().into(), f.ty.into(), f.offset.into()]))
                        .collect(),
                ),
            ),
        Type::Enum { name, size, values } => o.with("kind", "enum").with("name", name.as_str()).with("size", *size).with(
            "values",
            Json::Arr(values.iter().map(|(n, v)| Json::Arr(vec![n.as_str().into(), (*v).into()])).collect()),
        ),
        Type::Function { ret, params } => o.with("kind", "function").with_opt("ret", *ret).with("params", params.clone()),
        Type::Typedef { name, ty } => o.with("kind", "typedef").with("name", name.as_str()).with("type", *ty),
        Type::BasicString => o.with("kind", "basic-string"),
        Type::BitField { ty, bit, bits } => o.with("kind", "bitfield").with("type", *ty).with("bit", *bit).with("bits", *bits),
        Type::DynArray { elem, dims } => o.with("kind", "dynarray").with("elem", *elem).with("dims", *dims),
        Type::Fixed8 { signed } => o.with("kind", "fixed8").with("signed", *signed),
    }
}

/// The inverse of [`type_json`].
pub fn parse_type(j: &Json) -> Result<Type, String> {
    let s = |k: &str| j.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let n = |k: &str| int(j.get(k));
    let opt = |k: &str| j.get(k).map(|x| int(Some(x))).transpose().map(|o| o.map(|n| n as u32));
    Ok(match j.get("kind").and_then(Json::as_str).ok_or("type: kind")? {
        "void" => Type::Void,
        "int" => Type::Int { name: s("name"), size: n("size")? as u8, signed: j.get("signed").and_then(Json::as_bool).unwrap_or(false) },
        "bool" => Type::Bool,
        "char" => Type::Char { signed: j.get("signed").and_then(Json::as_bool).unwrap_or(false) },
        "fixed" => Type::Fixed,
        "fixed8" => Type::Fixed8 { signed: j.get("signed").and_then(Json::as_bool).unwrap_or(true) },
        "float" => Type::Float,
        "pointer" => Type::Pointer { to: opt("to")? },
        "array" => Type::Array {
            elem: n("elem")? as u32,
            dims: j
                .get("dims")
                .and_then(Json::as_arr)
                .unwrap_or(&[])
                .iter()
                .map(|d| {
                    let v = d.as_arr().ok_or("dim")?;
                    Ok(Dim { lo: int(v.first())? as i32, count: int(v.get(1))? as u32 })
                })
                .collect::<Result<_, String>>()?,
        },
        k @ ("struct" | "union") => Type::Struct {
            name: s("name"),
            size: n("size")? as u32,
            union: k == "union",
            fields: j
                .get("fields")
                .and_then(Json::as_arr)
                .unwrap_or(&[])
                .iter()
                .map(|f| {
                    let v = f.as_arr().ok_or("field")?;
                    Ok(Field {
                        name: v.first().and_then(Json::as_str).unwrap_or("").into(),
                        ty: int(v.get(1))? as u32,
                        offset: int(v.get(2))? as u32,
                    })
                })
                .collect::<Result<_, String>>()?,
        },
        "enum" => Type::Enum {
            name: s("name"),
            size: n("size")? as u8,
            values: j
                .get("values")
                .and_then(Json::as_arr)
                .unwrap_or(&[])
                .iter()
                .map(|f| {
                    let v = f.as_arr().ok_or("enum value")?;
                    Ok((v.first().and_then(Json::as_str).unwrap_or("").to_string(), int(v.get(1))?))
                })
                .collect::<Result<_, String>>()?,
        },
        "function" => Type::Function {
            ret: opt("ret")?,
            params: j
                .get("params")
                .and_then(Json::as_arr)
                .unwrap_or(&[])
                .iter()
                .map(|x| int(Some(x)).map(|n| n as u32))
                .collect::<Result<_, _>>()?,
        },
        "typedef" => Type::Typedef { name: s("name"), ty: n("type")? as u32 },
        "basic-string" => Type::BasicString,
        "bitfield" => Type::BitField { ty: n("type")? as u32, bit: n("bit")? as u8, bits: n("bits")? as u8 },
        "dynarray" => Type::DynArray { elem: n("elem")? as u32, dims: n("dims")? as u8 },
        k => return Err(format!("unknown type kind {k}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DebugInfo {
        let mut d = DebugInfo::new("zxc test", "debug");
        let f = d.file("main.c", Lang::C, b"int main(void) { return 0; }");
        let int = d.add_type(Type::Int { name: "int".into(), size: 2, signed: true });
        let u8t = d.add_type(Type::Int { name: "unsigned char".into(), size: 1, signed: false });
        let arr = d.add_type(Type::Array { elem: u8t, dims: vec![Dim { lo: 0, count: 3 }] });
        let st = d.add_type(Type::Struct {
            name: "pt".into(),
            size: 4,
            union: false,
            fields: vec![Field { name: "x".into(), ty: int, offset: 0 }, Field { name: "y".into(), ty: int, offset: 2 }],
        });
        let fs = d.add_scope(Scope { kind: ScopeKind::Function, parent: Some(0), file: Some(f), ranges: vec![(Addr::flat(0x8000), 0x20)] });
        let v = d.add_variable(Variable {
            name: "n".into(),
            ty: int,
            scope: fs,
            line: 1,
            param: true,
            locs: vec![LocRange { range: None, loc: Location::Static(Addr::flat(0x9000)) }],
        });
        d.add_variable(Variable { name: "a".into(), ty: arr, scope: 0, line: 1, param: false, locs: vec![LocRange { range: None, loc: Location::Static(Addr::flat(0x9002)) }] });
        d.add_variable(Variable {
            name: "p".into(),
            ty: st,
            scope: fs,
            line: 2,
            param: false,
            locs: vec![
                LocRange { range: Some((Addr::flat(0x8004), 4)), loc: Location::Frame(FrameReg::Ix, -4) },
                LocRange { range: Some((Addr::flat(0x8008), 2)), loc: Location::Regs(vec!["L".into(), "H".into(), "E".into(), "D".into()]) },
            ],
        });
        d.functions.push(Function {
            name: "main".into(),
            symbol: "_main".into(),
            lang: Lang::C,
            entry: Addr::flat(0x8000),
            ranges: vec![(Addr::flat(0x8000), 0x20)],
            prologue_end: Some(Addr::flat(0x8002)),
            frame: FrameKind::Static { base: Addr::flat(0x9000), size: 2 },
            contract: Some("main() -> HL=r:i16 clobbers all".into()),
            params: vec![v],
            ret: Some(int),
            scope: fs,
            file: f,
            line: 1,
            skip: false,
        });
        d.lines.push(LineRow { start: Addr::flat(0x8000), len: 4, file: f, line: 1, col: 1, flags: flags::STMT, inline: None });
        d.lines.push(LineRow { start: Addr::flat(0x8004), len: 6, file: f, line: 2, col: 3, flags: flags::STMT, inline: None });
        d.unwind.push(UnwindRow { start: Addr::flat(0x8000), len: 0x20, cfa_reg: FrameReg::Sp, cfa_off: 0, ix_saved: None });
        d.call_sites.push(CallSite { addr: Addr::flat(0x8004), ret: Addr::flat(0x8007), callee: "_f".into(), file: f, line: 2 });
        d.symbols.push(Symbol { name: "_main".into(), addr: Addr::flat(0x8000), kind: SymKind::Code, ty: None });
        d.chunks.push(Chunk { start: Addr::flat(0x8000), len: 0x20, hash: 7 });
        d.finish();
        d
    }

    #[test]
    fn json_round_trip_and_queries() {
        let d = sample();
        let text = d.to_json();
        let back = DebugInfo::from_json(&text).unwrap();
        assert_eq!(back, d);
        assert_eq!(back.line_at(Addr::flat(0x8005)).unwrap().line, 2);
        assert!(back.line_at(Addr::flat(0x800A)).is_none());
        assert_eq!(back.breakpoints("main.c", 2), vec![Addr::flat(0x8004)]);
        assert_eq!(back.describe(Addr::flat(0x8001)).as_deref(), Some("main.c:1"));
        assert_eq!(back.function_at(Addr::flat(0x8010)).unwrap().name, "main");
        let p = back.variable_at("p", Addr::flat(0x8005)).unwrap();
        assert_eq!(back.location(p, Addr::flat(0x8005)), Location::Frame(FrameReg::Ix, -4));
        assert_eq!(back.location(p, Addr::flat(0x8010)), Location::OptimisedOut);
        assert!(DebugInfo::from_json("{\"format\":\"x\"}").is_err());
    }

    #[test]
    fn values_and_unwinding() {
        let d = sample();
        let mut mem = vec![0u8; 65536];
        mem[0x9000] = 0xFE;
        mem[0x9001] = 0xFF;
        mem[0x9002..0x9005].copy_from_slice(&[1, 2, 65]);
        let read = |a: u16| mem[a as usize];
        let regs = Regs { pc: 0x8001, sp: 0xFF00, ..Default::default() };
        let n = d.variable_at("n", Addr::flat(0x8001)).unwrap();
        let bytes = d.read_variable(n, &regs, &read).unwrap();
        assert_eq!(d.format_value(d.variables[n as usize].ty, &bytes), "-2");
        let a = d.variable_at("a", Addr::flat(0x8001)).unwrap();
        let bytes = d.read_variable(a, &regs, &read).unwrap();
        assert_eq!(d.format_value(d.variables[a as usize].ty, &bytes), "[1, 2, 65 'A']".replace(" 'A'", "")); // u8 ints
        let pt = d.types.iter().position(|t| matches!(t, Type::Struct { .. })).unwrap() as u32;
        assert_eq!(d.format_value(pt, &[5, 0, 0xFF, 0xFF]), "{x = 5, y = -1}");
        let fl = Type::Float;
        let mut d2 = d.clone();
        let ft = d2.add_type(fl);
        assert_eq!(d2.format_value(ft, &[0, 0, 42, 0, 0]), "42");
        // main is the outermost frame.
        let st = d.unwind(&regs, &read);
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].function.as_deref(), Some("main"));
        assert_eq!(st[0].line, 1);
    }

    /// 16.8 values (a fraction byte, then the 16-bit integer part): their
    /// exact decimals, in a record, and through the JSON.
    #[test]
    fn fixed8_values() {
        assert_eq!(fixed8_text(0x00_6480, true), "100.5");
        assert_eq!(fixed8_text(0xFF_FD41, true), "-2.74609375");
        assert_eq!(fixed8_text(0xFF_FD41, false), "65533.25390625");
        assert_eq!(fixed8_text(0x80_0000, true), "-32768");
        assert_eq!(fixed8_text(0x80_0001, false), "32768.00390625");
        assert_eq!(fixed8_text(0xFF_FFFF, true), "-0.00390625");
        assert_eq!(fixed8_text(0, true), "0");
        assert_eq!(fixed8_text(0x12_FF_00_01, true), "-255.99609375", "only the low 24 bits");
        let mut d = sample();
        let u8t = d.types.iter().position(|t| matches!(t, Type::Int { size: 1, .. })).unwrap() as u32;
        let fx = d.add_type(Type::Fixed8 { signed: true });
        let ux = d.add_type(Type::Fixed8 { signed: false });
        let st = d.add_type(Type::Struct {
            name: "actor".into(),
            size: 6,
            union: false,
            fields: vec![
                Field { name: "x_frac".into(), ty: u8t, offset: 0 },
                Field { name: "x".into(), ty: fx, offset: 0 },
                Field { name: "s".into(), ty: ux, offset: 3 },
            ],
        });
        assert_eq!(d.size_of(fx), 3);
        let bytes = [0x80, 0xFF, 0xFF, 0x40, 0x00, 0x80];
        assert_eq!(d.format_value(st, &bytes), "{x_frac = 128, x = -0.5, s = 32768.25}");
        let back = DebugInfo::from_json(&d.to_json()).unwrap();
        assert_eq!(back, d);
        assert_eq!(back.format_value(st, &bytes), "{x_frac = 128, x = -0.5, s = 32768.25}");
    }
}

/// The exact decimal of a 16.8 value from its 3 bytes (`raw`, the low
/// 24 bits, little-endian): `-12.5`, `200.00390625`.
pub fn fixed8_text(raw: u32, signed: bool) -> String {
    let raw = raw & 0xFF_FFFF;
    let v = if signed && raw & 0x80_0000 != 0 { raw as i64 - 0x100_0000 } else { raw as i64 };
    // As a 16.16 value, whose exact decimal fixed_text writes (an
    // unsigned 16.8 past 32767 is written by hand).
    if (-0x80_0000..0x80_0000).contains(&v) {
        return fixed_text((v << 8) as i32);
    }
    let (int, mut frac) = (v >> 8, v & 0xFF);
    let mut s = int.to_string();
    if frac != 0 {
        s.push('.');
        while frac != 0 {
            frac *= 10;
            s.push(char::from(b'0' + (frac >> 8) as u8));
            frac &= 0xFF;
        }
    }
    s
}

/// A Fixed 16.16 value exactly, as BASIC's PRINT shows it (`0.75`, `-2.5`,
/// `0.0999908447265625`).
pub fn fixed_text(raw: i32) -> String {
    let neg = raw < 0;
    let m = (raw as i64).unsigned_abs();
    let (int, mut frac) = (m >> 16, m & 0xFFFF);
    let mut s = format!("{}{int}", if neg { "-" } else { "" });
    if frac != 0 {
        s.push('.');
        while frac != 0 {
            frac *= 10;
            s.push(char::from(b'0' + (frac >> 16) as u8));
            frac &= 0xFFFF;
        }
    }
    s
}
