//! zx-lang: the studio's language service for asm, C and BASIC, with no
//! UI (docs/studio/UPLAN.md, U7.3). Plain data in, plain data out:
//! positions are (line, column in characters), 0-based, and every span
//! also carries byte offsets. Built on the real front ends: `zxc-c`'s
//! preprocessor and parser (with its opt-in name index), `zxc-basic`'s
//! preprocessor, lexer and parser, `z80-asm`'s line reader, the `;@`
//! contracts of `zxc-contract`, the project build of `zxc`, and the
//! emulator's Z80 core for instruction timing. See README.md.

#![forbid(unsafe_code)]

mod asm;
mod basic;
mod c;
mod project;
mod sig;
mod actions;
pub mod text;
pub mod timing;

use std::collections::HashMap;

pub use actions::CodeAction;
pub use project::{Document, Project};
pub use sig::SignatureHelp;

/// An editor position: 0-based line, 0-based column in characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

impl Pos {
    pub fn new(line: u32, col: u32) -> Pos {
        Pos { line, col }
    }
}

/// A range of a document: positions and byte offsets (end exclusive).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: Pos,
    pub end: Pos,
    pub start_offset: usize,
    pub end_offset: usize,
}

/// A span of a project file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Location {
    /// Project-relative path (`../kit/sprites.asm`, `build/include/kit.h`).
    pub path: String,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Asm,
    C,
    Basic,
    /// `ferrite-game.toml`.
    Manifest,
    Other,
}

impl Lang {
    pub fn of(path: &str) -> Lang {
        let l = path.to_ascii_lowercase();
        if l.ends_with(".asm") || l.ends_with(".inc") || l.ends_with(".z80") || l.ends_with(".z80s") || l.ends_with(".s") {
            Lang::Asm
        } else if l.ends_with(".c") || l.ends_with(".h") {
            Lang::C
        } else if l.ends_with(".bas") || l.ends_with(".bi") {
            Lang::Basic
        } else if l.ends_with("ferrite-game.toml") {
            Lang::Manifest
        } else {
            Lang::Other
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// An error or warning, at the span the front end reports (its column
/// widened to the word there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub path: String,
    pub span: Span,
    pub severity: Severity,
    pub message: String,
    /// BASIC's `B0xxx`/`Z0xxx` codes.
    pub code: Option<String>,
    /// What reported it: `c`, `basic`, `asm`, `contract`, `build`.
    pub source: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    /// asm: a global label.
    Label,
    /// asm: `.local` (`parent.local`).
    LocalLabel,
    /// asm: EQU / DEFL / `=`.
    Equ,
    Function,
    Variable,
    Parameter,
    Field,
    Struct,
    Typedef,
    EnumConst,
    Macro,
    /// BASIC: CONST.
    Const,
    /// BASIC: a label or line number.
    LineLabel,
    /// BASIC: a TYPE record.
    Record,
    /// An included file.
    File,
}

/// A symbol of a document (outline, go to symbol).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub location: Location,
    /// Type, signature or value.
    pub detail: String,
    /// The function, record or parent label it is in.
    pub container: Option<String>,
}

/// What hover shows: Markdown-free plain text, in sections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hover {
    /// The word hovered.
    pub span: Span,
    /// First line: the declaration or instruction (`uint8_t x`,
    /// `spr_set(A=slot:u8, ...)`, `LD A,(IX+$05)`).
    pub title: String,
    /// Further lines: type, value, address, contract, T-states, doc.
    pub lines: Vec<String>,
}

impl Hover {
    pub fn text(&self) -> String {
        let mut s = self.title.clone();
        for l in &self.lines {
            s.push('\n');
            s.push_str(l);
        }
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CompletionKind {
    Local,
    Parameter,
    Field,
    Global,
    Function,
    /// A Game Kit routine, variable or constant.
    Kit,
    Macro,
    Type,
    Constant,
    Label,
    Keyword,
    Mnemonic,
    Register,
    Condition,
    Directive,
    Pragma,
    /// A `ferrite-game.toml` key.
    Key,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub label: String,
    /// What to insert in place of [`Completions::replace`].
    pub insert: String,
    /// One line: a type, signature, value or contract.
    pub detail: String,
    pub kind: CompletionKind,
    /// Lower first.
    pub rank: u32,
}

/// The completion list at a position: the items (best first) and the
/// span of the word they replace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completions {
    pub replace: Span,
    pub items: Vec<Completion>,
}

/// One edit of a rename.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextEdit {
    pub path: String,
    pub span: Span,
    pub new_text: String,
}

/// T-states and bytes of one source line (0-based `line`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineCost {
    pub line: u32,
    pub bytes: u32,
    /// Every instruction of the line once: taken (larger) and not taken
    /// (smaller); equal for straight code.
    pub t: u32,
    pub t_not: u32,
    /// asm: the contended range when the line's address is in contended
    /// memory (from the last build's address).
    pub contended: Option<(u32, u32)>,
    /// asm: the instruction (one per line), for the gutter's tooltip.
    pub text: String,
}

/// S6: the bytes a compiled (C or BASIC) file's lines and functions
/// came to in the last build (the Editor's bytes column). Every byte of a
/// function is on one of its lines (code without a source line on the
/// function's first line), so a function's lines add up to its size.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileBytes {
    /// (0-based line, bytes), in line order.
    pub lines: Vec<(u32, u32)>,
    pub functions: Vec<FunctionSize>,
}

/// One compiled function of a file (S6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionSize {
    pub name: String,
    /// 0-based: its first line and the last line its code has.
    pub line: u32,
    pub last: u32,
    pub bytes: u32,
    /// The 128K bank it is in (`None`: main memory).
    pub bank: Option<u8>,
    pub addr: u16,
}

/// The result of a full build.
#[derive(Clone, Debug)]
pub struct BuildResult {
    pub ok: bool,
    pub diagnostics: Vec<Diagnostic>,
    /// The summary line (`3 C errors`, or the build report's first line).
    pub summary: String,
}

// ------------------------------------------------------------ the index

/// A definition (or declaration) of a symbol.
#[derive(Clone, Debug)]
pub(crate) struct Def {
    /// Identity across files and languages (`g:spr_set` for the asm
    /// routine, its `kit_spr_set` binding and their calls).
    pub key: String,
    pub name: String,
    pub kind: SymbolKind,
    pub path: String,
    /// 0-based line, 0-based byte column, length in bytes.
    pub line: u32,
    pub col: u32,
    pub len: u32,
    pub detail: String,
    /// A declaration only (a prototype, `extern`, a binding).
    pub decl: bool,
    pub container: Option<String>,
}

/// An occurrence of a symbol (definitions included).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Occ {
    pub key: String,
    pub path: String,
    pub line: u32,
    pub col: u32,
    pub len: u32,
    pub def: bool,
}

/// What one analysis (a C translation unit, a BASIC program, an asm
/// file) found.
#[derive(Default)]
pub(crate) struct Unit {
    /// Every file read and its text's hash (the cache is valid while all
    /// are unchanged).
    pub deps: Vec<(String, u64)>,
    pub defs: Vec<Def>,
    pub occ: Vec<Occ>,
    pub diags: Vec<Diagnostic>,
    pub c: Option<c::CInfo>,
    pub basic: Option<basic::BInfo>,
    pub asm: Option<asm::AInfo>,
}

impl Unit {
    fn add_def(&mut self, d: Def) {
        self.occ.push(Occ { key: d.key.clone(), path: d.path.clone(), line: d.line, col: d.col, len: d.len, def: true });
        self.defs.push(d);
    }
    fn add_ref(&mut self, key: String, path: &str, line: u32, col: u32, len: u32) {
        self.occ.push(Occ { key, path: path.to_string(), line, col, len, def: false });
    }
}

/// Words of each language that cannot be names.
pub(crate) fn is_keyword(lang: Lang, w: &str) -> bool {
    match lang {
        Lang::C => c::KEYWORDS.contains(&w),
        Lang::Basic => zxc_basic::lex::keyword(&w.to_ascii_uppercase()).is_some() || zxc_basic::lex::keyword(w).is_some(),
        Lang::Asm => {
            let u = w.to_ascii_uppercase();
            z80_asm::tooling::mnemonics().contains(&u.as_str())
                || z80_asm::tooling::directives().contains(&u.as_str())
                || z80_asm::tooling::is_register(w)
                || asm::CONDITIONS.contains(&u.as_str())
        }
        _ => false,
    }
}

/// Rank, then label: the order completion lists use.
pub(crate) fn sort_items(items: &mut Vec<Completion>, prefix: &str) {
    let p = prefix.to_ascii_lowercase();
    items.retain(|i| p.is_empty() || i.label.to_ascii_lowercase().contains(&p));
    for i in items.iter_mut() {
        let l = i.label.to_ascii_lowercase();
        // Prefix matches first, exact case first, then the kind's rank.
        let m = if i.label.starts_with(prefix) { 0 } else if l.starts_with(&p) { 1 } else { 2 };
        i.rank += m * 100;
    }
    items.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.label.len().cmp(&b.label.len())).then_with(|| a.label.cmp(&b.label)));
    let mut seen = std::collections::HashSet::new();
    items.retain(|i| seen.insert((i.label.clone(), i.kind)));
    if !actions::COMPLETE_ALL.with(|c| c.get()) {
        items.truncate(200);
    }
}

pub(crate) type Values = HashMap<String, i64>;
