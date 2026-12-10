//! The Editor (U7.0; was the Z80 assembler window): tabs of files and
//! untitled texts in Z80 assembler, C and BASIC, each with its own text,
//! cursor, find bar, scroll and undo, coloured by language, with line
//! numbers, errors you can click and a listing. Quick open (Ctrl+P), find
//! in files (Ctrl+Shift+F), go to symbol (Ctrl+Shift+O), most recently
//! used tab switching (Ctrl+Tab) and cursor history (Alt+Left/Right).
//! Opening a file never fails because another tab has changes; closing a
//! changed tab asks first. The tabs and their unsaved text survive a
//! restart (autosave files in Ferrite's data folder, never the user's
//! files).
//!
//! For assembler, "Run" assembles into memory and then calls the entry
//! point as if with a CALL from wherever the machine is (PC is pushed, so a
//! final RET returns there, e.g. to BASIC): keep IY and HL' intact, as for
//! any routine called from BASIC. "Save .tap" writes a tape with a BASIC
//! loader instead. A game project's files also get its Build and Build &
//! Run.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, RichText};

use super::Action;
use crate::emu::DebugCmd;
use crate::symbols::Symbols;

pub const EXAMPLE: &str = "\
; Ferrite assembler example. Run it from the BASIC prompt:
; it prints a greeting, then cycles the border for five seconds
; and returns to BASIC.

        ORG $8000

start:  ld a,2              ; channel 2: the upper screen
        call $1601          ; CHAN-OPEN
        ld hl,message
.print: ld a,(hl)
        or a
        jr z,.border
        rst 16              ; print the character in A
        inc hl
        jr .print

.border:
        ld b,250            ; 250 frames
.cycle: ld a,b
        and 7
        out ($FE),a         ; border colour
        halt                ; wait for the next frame
        djnz .cycle
        ld a,7
        out ($FE),a         ; white again
        ret                 ; back to BASIC

message:
        db \"HELLO FROM FERRITE!\",13,0

        END start
";

const MNEMONICS: &[&str] = &[
    "ADC", "ADD", "AND", "BIT", "CALL", "CCF", "CP", "CPD", "CPDR", "CPI", "CPIR", "CPL", "DAA", "DEC", "DI", "DJNZ",
    "EI", "EX", "EXX", "HALT", "IM", "IN", "INC", "IND", "INDR", "INI", "INIR", "JP", "JR", "LD", "LDD", "LDDR", "LDI",
    "LDIR", "NEG", "NOP", "OR", "OTDR", "OTIR", "OUT", "OUTD", "OUTI", "POP", "PUSH", "RES", "RET", "RETI", "RETN",
    "RL", "RLA", "RLC", "RLCA", "RLD", "RR", "RRA", "RRC", "RRCA", "RRD", "RST", "SBC", "SCF", "SET", "SLA", "SLL",
    "SL1", "SLI", "SRA", "SRL", "SUB", "XOR",
];
const DIRECTIVES: &[&str] = &[
    "ORG", "EQU", "DEFL", "DB", "DEFB", "BYTE", "DM", "DEFM", "DZ", "DC", "DW", "DEFW", "WORD", "DS", "DEFS", "BLOCK",
    "ALIGN", "INCBIN", "BINARY", "IF", "ELSE", "ENDIF", "IFDEF", "IFNDEF", "ASSERT", "ENT", "END",
];
const REGISTERS: &[&str] = &[
    "A", "B", "C", "D", "E", "H", "L", "I", "R", "F", "AF", "BC", "DE", "HL", "SP", "IX", "IY", "IXH", "IXL", "IYH",
    "IYL", "HX", "LX", "HY", "LY", "AF'", "NZ", "Z", "NC", "PO", "PE", "P", "M",
];

// The syntax colours are theme tokens (U7.1).
const C_TEXT: Color32 = theme::SYN_TEXT;
const C_COMMENT: Color32 = theme::SYN_COMMENT;
const C_LABEL: Color32 = theme::SYN_LABEL;
const C_MNEMONIC: Color32 = theme::SYN_KEYWORD;
const C_DIRECTIVE: Color32 = theme::SYN_DIRECTIVE;
const C_NUMBER: Color32 = theme::SYN_NUMBER;
const C_STRING: Color32 = theme::SYN_STRING;
const C_REGISTER: Color32 = theme::SYN_REGISTER;

/// Syntax colouring for one source text.
fn highlight(text: &str, font: FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    let fmt = |c: Color32| TextFormat { font_id: font.clone(), color: c, ..Default::default() };
    for (li, line) in text.split_inclusive('\n').enumerate() {
        let _ = li;
        let mut i = 0;
        let b = line.as_bytes();
        let mut first_word = true;
        while i < b.len() {
            let c = b[i] as char;
            if c == ';' {
                job.append(&line[i..], 0.0, fmt(C_COMMENT));
                break;
            }
            if c == '"' || c == '\'' {
                let mut j = i + 1;
                while j < b.len() && b[j] as char != c && b[j] != b'\n' {
                    j += if b[j] == b'\\' && c == '"' { 2 } else { 1 };
                }
                let end = (j + 1).min(b.len());
                // `AF'` is a register, not a string.
                if c == '\'' && i >= 2 && line[..i].to_ascii_uppercase().ends_with("AF") {
                    job.append("'", 0.0, fmt(C_REGISTER));
                    i += 1;
                    continue;
                }
                job.append(&line[i..end], 0.0, fmt(C_STRING));
                i = end;
                continue;
            }
            if c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$' || c == '#' || c == '%' {
                let mut j = i;
                while j < b.len()
                    && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'_' | b'.' | b'$' | b'#' | b'%' | b'@'))
                {
                    j += 1;
                }
                let word = &line[i..j];
                let upper = word.to_ascii_uppercase();
                let at_col0 = i == 0;
                let is_label = (j < b.len() && b[j] == b':')
                    || (at_col0
                        && !MNEMONICS.contains(&upper.as_str())
                        && !DIRECTIVES.contains(&upper.trim_start_matches('.')));
                let color = if is_label && first_word {
                    C_LABEL
                } else if MNEMONICS.contains(&upper.as_str()) {
                    C_MNEMONIC
                } else if DIRECTIVES.contains(&upper.trim_start_matches('.')) {
                    C_DIRECTIVE
                } else if REGISTERS.contains(&upper.as_str()) {
                    C_REGISTER
                } else if word.starts_with(|c: char| c.is_ascii_digit() || c == '$' || c == '#' || c == '%') {
                    C_NUMBER
                } else {
                    C_TEXT
                };
                job.append(word, 0.0, fmt(color));
                first_word = false;
                i = j;
                continue;
            }
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            job.append(&line[i..i + ch_len], 0.0, fmt(C_TEXT));
            i += ch_len;
        }
    }
    job
}

/// Syntax colouring for BASIC: keywords, strings, numbers, comments,
/// line numbers and labels, preprocessor lines; `ASM ... END ASM` blocks
/// coloured as assembler. The whole text: [`highlight_basic_line`] line
/// after line.
fn highlight_basic(text: &str, font: FontId) -> LayoutJob {
    whole_text(text, font, highlight_basic_line)
}

/// The whole text coloured a line at a time by a stateful line colouring
/// (state 0 at the start), the newlines plain.
fn whole_text(text: &str, font: FontId, line_hl: fn(u8, &str, FontId) -> (LayoutJob, u8)) -> LayoutJob {
    let mut job = LayoutJob::default();
    let nl = TextFormat { font_id: font.clone(), color: C_TEXT, ..Default::default() };
    let mut state = 0;
    for line in text.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let (sub, out) = line_hl(state, body, font.clone());
        for sec in &sub.sections {
            job.append(&sub.text[sec.byte_range.start.0..sec.byte_range.end.0], 0.0, sec.format.clone());
        }
        if body.len() < line.len() {
            job.append("\n", 0.0, nl.clone());
        }
        state = out;
    }
    job
}

/// BASIC colouring of one line (no newline) from the state at its start
/// (0: BASIC, 1: inside an `ASM` block); returns the state after it
/// (U7.4: the Editor colours C and BASIC a line at a time and re-colours
/// from an edit only until a line's state is as before).
fn highlight_basic_line(state: u8, line: &str, font: FontId) -> (LayoutJob, u8) {
    let mut job = LayoutJob::default();
    let fmt = |c: Color32| TextFormat { font_id: font.clone(), color: c, ..Default::default() };
    let t = line.trim_start().to_ascii_uppercase();
    if state == 1 {
        if t.starts_with("END") && t[3..].trim_start().starts_with("ASM") {
            job.append(line, 0.0, fmt(C_MNEMONIC));
            return (job, 0);
        }
        return (highlight(line, font.clone()), 1);
    }
    if t.starts_with('#') {
        job.append(line, 0.0, fmt(C_DIRECTIVE));
        return (job, 0);
    }
    let mut out = 0;
    let b = line.as_bytes();
    let mut i = 0;
    let mut first_word = true;
    while i < b.len() {
        let c = b[i] as char;
        if c == '\'' {
            job.append(&line[i..], 0.0, fmt(C_COMMENT));
            break;
        }
        if c == '"' {
            let mut j = i + 1;
            while j < b.len() {
                if b[j] == b'"' {
                    if b.get(j + 1) == Some(&b'"') {
                        j += 2;
                        continue;
                    }
                    break;
                }
                j += 1;
            }
            let end = (j + 1).min(b.len());
            job.append(&line[i..end], 0.0, fmt(C_STRING));
            i = end;
            continue;
        }
        if c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '%' || c == '@' {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'_' | b'$' | b'.')) {
                j += 1;
            }
            let word = &line[i..j];
            let kw = zxc::zxc_basic::lex::keyword(word.trim_end_matches('$'));
            if kw == Some(zxc::zxc_basic::lex::Kw::Rem) {
                job.append(&line[i..], 0.0, fmt(C_COMMENT));
                break;
            }
            if kw == Some(zxc::zxc_basic::lex::Kw::Asm) && first_word {
                out = 1;
            }
            let label = first_word && (word.bytes().all(|x| x.is_ascii_digit()) || b.get(j) == Some(&b':'));
            let color = if label {
                C_LABEL
            } else if kw.is_some() {
                C_MNEMONIC
            } else if word.starts_with(|c: char| c.is_ascii_digit() || c == '$' || c == '%') {
                C_NUMBER
            } else {
                C_TEXT
            };
            job.append(word, 0.0, fmt(color));
            first_word = false;
            i = j;
            continue;
        }
        if c == ':' {
            first_word = true;
        }
        let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
        job.append(&line[i..i + ch_len], 0.0, fmt(C_TEXT));
        i += ch_len;
    }
    (job, out)
}


mod lang_ui;
mod nav;

use std::time::{Duration, Instant};

use super::code::find::{FindOpts, Matcher};
use super::code::{self, CodeProvider, CodeState, CodeView, Marks, Pos};
use super::keys::{self, Command};
use super::theme;

/// Seconds since the Editor first asked (undo grouping, the autosave
/// timer).
pub fn clock() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// The asm colouring (for tests of the code view).
#[cfg(test)]
pub fn highlight_for_asm(text: &str, font: FontId) -> LayoutJob {
    highlight(text, font)
}

/// The C colouring, whole and a line at a time (for tests of the code
/// view's incremental colouring, U7.4).
#[cfg(test)]
pub fn highlight_for_c(text: &str, font: FontId) -> LayoutJob {
    highlight_c(text, font)
}
#[cfg(test)]
pub fn highlight_line_for_c(state: u8, line: &str, font: FontId) -> (LayoutJob, u8) {
    highlight_c_line(state, line, font)
}

/// Unsaved text is autosaved this often while it changes (U7.1).
pub const AUTOSAVE_SECS: f64 = 30.0;
const MAX_MATCHES: usize = 100_000;
use crate::config::{EditorCfg, EditorTabCfg};

/// The Editor's languages: what colours the text, which buttons the
/// toolbar has and what Ctrl+Shift+O lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Asm,
    C,
    Basic,
    Text,
}

impl Lang {
    /// By the file's extension; no file: assembler (an untitled tab's
    /// language is [`Doc::lang`]'s: chosen or [`Lang::sniff`]ed, U7.3c).
    pub fn of(path: Option<&Path>) -> Lang {
        let Some(p) = path else { return Lang::Asm };
        let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "c" | "h" => Lang::C,
            "bas" | "bi" => Lang::Basic,
            "asm" | "s" | "inc" | "a80" | "z80" | "def" => Lang::Asm,
            _ => Lang::Text,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Lang::Asm => "Z80 assembler",
            Lang::C => "C",
            Lang::Basic => "BASIC",
            Lang::Text => "Text",
        }
    }

    pub const ALL: [Lang; 4] = [Lang::Asm, Lang::C, Lang::Basic, Lang::Text];

    /// The session's word for an untitled tab's chosen language (U7.3c).
    pub fn key(self) -> &'static str {
        match self {
            Lang::Asm => "asm",
            Lang::C => "c",
            Lang::Basic => "basic",
            Lang::Text => "text",
        }
    }

    pub fn from_key(k: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.key() == k)
    }

    /// The language service's language (Text: none, so no checks).
    pub fn service(self) -> zx_lang::Lang {
        match self {
            Lang::Asm => zx_lang::Lang::Asm,
            Lang::C => zx_lang::Lang::C,
            Lang::Basic => zx_lang::Lang::Basic,
            Lang::Text => zx_lang::Lang::Other,
        }
    }

    /// An untitled text's language by its content (U7.3c): cheap signals
    /// scored over the first 200 lines. C: preprocessor lines, `/* */` and
    /// `//`, braces, `;` line ends, C keywords and types. BASIC: line
    /// numbers before a keyword, upper-case keywords (PRINT, LET, DIM,
    /// SUB, END SUB, CONST ... AS), `'` and REM comments. Asm: mnemonics
    /// after the line's indent, `label:` at column 0, `;` comments, `org`,
    /// `equ`, `db`. Prose (or nothing that scores) is Text.
    pub fn sniff(text: &str) -> Lang {
        let (mut c, mut b, mut a, mut t) = (0u32, 0u32, 0u32, 0u32);
        let mut in_block = false;
        for raw in text.lines().take(200) {
            let s = raw.trim();
            if s.is_empty() {
                continue;
            }
            if in_block {
                c += 1;
                in_block = !s.contains("*/");
                continue;
            }
            if s.starts_with("/*") {
                c += 2;
                in_block = !s.contains("*/");
                continue;
            }
            if s.starts_with("//") {
                c += 2;
                continue;
            }
            if s.starts_with(';') {
                a += 2;
                continue;
            }
            if s.starts_with('\'') || s.starts_with("REM ") || s == "REM" {
                b += 2;
                continue;
            }
            if let Some(d) = s.strip_prefix('#') {
                let d = d.trim_start();
                let w = first_word(d);
                if w == "include" {
                    let f = d[w.len()..].trim().trim_matches(['"', '<', '>']).to_ascii_lowercase();
                    match f.rsplit('.').next().unwrap_or("") {
                        "bas" | "bi" => b += 4,
                        "asm" | "inc" | "s" | "z80" => a += 4,
                        _ => c += 4,
                    }
                    continue;
                }
                if matches!(w, "define" | "ifdef" | "ifndef" | "endif" | "pragma" | "undef" | "if" | "elif" | "else") {
                    c += 4;
                    continue;
                }
                if s.starts_with("# ") || s.starts_with("## ") {
                    t += 2;
                    continue;
                }
            }
            // BASIC: a line number, then a keyword.
            let digits = s.bytes().take_while(u8::is_ascii_digit).count();
            let after = s[digits..].trim_start();
            let w = first_word(after);
            let upper = w.to_ascii_uppercase();
            let basic_kw = BASIC_SNIFF.contains(&upper.as_str());
            if digits > 0 && basic_kw && matches!(s.as_bytes().get(digits), Some(b' ' | b'\t')) {
                b += 4;
                continue;
            }
            let code_end = s.ends_with(';') || s.ends_with('{') || s.ends_with('}') || s.starts_with('}');
            if basic_kw && w == upper && !code_end && !after[w.len()..].starts_with('(') {
                b += 2;
                if s.contains(" AS ") || s.starts_with("END ") {
                    b += 1;
                }
                continue;
            }
            // C.
            let w0 = first_word(s);
            let mut code = false;
            if s == "{" || s == "}" || s == "};" || s.ends_with('{') || s.starts_with('}') {
                c += 2;
                code = true;
            }
            if s.ends_with(';') && s.len() > 1 {
                let p = s.as_bytes()[s.len() - 2];
                if p.is_ascii_alphanumeric() || matches!(p, b')' | b']' | b'"' | b'\'' | b'+' | b'-' | b'_') {
                    c += 1;
                    code = true;
                }
            }
            if C_KEYWORDS.contains(&w0) || C_TYPES.contains(&w0) {
                c += 2;
                continue;
            }
            if code {
                continue;
            }
            // Asm.
            let indented = raw.starts_with([' ', '\t']);
            let lw = w0.to_ascii_lowercase();
            let rest = s[w0.len()..].trim_start();
            if !indented && !w0.is_empty() && rest.starts_with(':') && !rest.starts_with("::") {
                a += 2;
                let op = first_word(rest[1..].trim_start()).to_ascii_lowercase();
                if ASM_SNIFF.contains(&op.as_str()) {
                    a += 2;
                }
                continue;
            }
            if indented && ASM_SNIFF.contains(&lw.as_str()) {
                a += 3;
                continue;
            }
            let w1 = first_word(rest.trim_start_matches(':').trim_start()).to_ascii_lowercase();
            if matches!(w1.as_str(), "equ" | "db" | "dw" | "ds" | "defb" | "defw" | "defs" | "defm") || matches!(lw.as_str(), "org" | ".org") {
                a += 3;
                continue;
            }
            // Prose: words and spaces, little punctuation.
            let words = s.split_whitespace().count();
            if words >= 5 && !s.contains(['{', '}', '=', ';', '(']) {
                t += 1;
            }
        }
        let best = c.max(b).max(a);
        if best < 4 || t >= best {
            return Lang::Text;
        }
        if c == best {
            Lang::C
        } else if a == best {
            Lang::Asm
        } else {
            Lang::Basic
        }
    }
}

/// The identifier at the start of `s` (letters, digits, `_`, `$`, `.`).
fn first_word(s: &str) -> &str {
    let n = s.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' || ch == '.')).unwrap_or(s.len());
    &s[..n]
}

/// BASIC keywords that start a statement (for [`Lang::sniff`]).
const BASIC_SNIFF: &[&str] = &[
    "PRINT", "LET", "GO", "GOTO", "GOSUB", "DIM", "SUB", "FUNCTION", "END", "CONST", "IF", "FOR", "NEXT", "RETURN",
    "REM", "BORDER", "PAPER", "INK", "CLS", "POKE", "RANDOMIZE", "INPUT", "DATA", "READ", "RESTORE", "BEEP", "PAUSE",
    "PLOT", "DRAW", "CIRCLE", "WHILE", "WEND", "LOOP", "DO", "ELSE", "ELSEIF", "TYPE", "DECLARE", "STOP", "SELECT",
    "CASE", "ASM",
];

/// Z80 mnemonics and directives (for [`Lang::sniff`]).
const ASM_SNIFF: &[&str] = &[
    "ld", "call", "ret", "jp", "jr", "push", "pop", "inc", "dec", "add", "adc", "sub", "sbc", "and", "or", "xor", "cp",
    "djnz", "ex", "exx", "halt", "di", "ei", "out", "in", "ldir", "lddr", "ldi", "ldd", "cpir", "nop", "rla", "rra",
    "rlca", "rrca", "rl", "rr", "rlc", "rrc", "sla", "sra", "srl", "bit", "set", "res", "neg", "cpl", "scf", "ccf",
    "im", "rst", "otir", "inir", "outi", "reti", "retn", "org", "equ", "db", "dw", "ds", "defb", "defw", "defs",
    "defm", "include", "incbin", "macro", "endm", "align", "ent",
];

const C_KEYWORDS: &[&str] = &[
    "break", "case", "continue", "default", "do", "else", "for", "goto", "if", "return", "switch", "while", "sizeof",
    "typedef", "struct", "union", "enum", "static", "extern", "const", "volatile", "inline", "register", "restrict",
    "asm", "__asm", "__endasm",
];
const C_TYPES: &[&str] = &[
    "void", "char", "short", "int", "long", "float", "double", "signed", "unsigned", "_Bool", "bool", "uint8_t",
    "int8_t", "uint16_t", "int16_t", "uint32_t", "int32_t", "size_t", "u8", "u16", "i8", "i16",
];
const C_CONSTANTS: &[&str] = &["true", "false", "NULL"];

/// The end of a quoted run starting at `i` (the quote `q`): after the
/// closing quote, or at the end of the line; on a character boundary.
fn quoted_end(text: &str, i: usize, q: u8) -> usize {
    let b = text.as_bytes();
    let mut j = i + 1;
    while j < b.len() && b[j] != q && b[j] != b'\n' {
        j += if b[j] == b'\\' { 2 } else { 1 };
    }
    let mut end = (j + 1).min(b.len());
    if j < b.len() && b[j] == b'\n' {
        end = j;
    }
    while end < b.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    end.min(b.len())
}

/// Syntax colouring for C: keywords, types, strings and characters,
/// numbers, comments (`//`, `/* */` over lines), preprocessor lines and
/// function names. The whole text: [`highlight_c_line`] line after line.
fn highlight_c(text: &str, font: FontId) -> LayoutJob {
    whole_text(text, font, highlight_c_line)
}

/// C colouring of one line (no newline) from the state at its start (0:
/// code, 1: inside a `/* */` comment, 2: a preprocessor line continued
/// with `\`); returns the state after it.
fn highlight_c_line(state: u8, line: &str, font: FontId) -> (LayoutJob, u8) {
    let mut job = LayoutJob::default();
    let fmt = |c: Color32| TextFormat { font_id: font.clone(), color: c, ..Default::default() };
    let b = line.as_bytes();
    let continued = b.last() == Some(&b'\\');
    let directive = |job: &mut LayoutJob, from: usize| {
        let l = &line[from..];
        match l.find("//") {
            Some(k) => {
                job.append(&l[..k], 0.0, fmt(C_DIRECTIVE));
                job.append(&l[k..], 0.0, fmt(C_COMMENT));
            }
            None => job.append(l, 0.0, fmt(C_DIRECTIVE)),
        }
    };
    let mut i = 0;
    match state {
        1 => match line.find("*/") {
            Some(k) => {
                job.append(&line[..k + 2], 0.0, fmt(C_COMMENT));
                i = k + 2;
            }
            None => {
                job.append(line, 0.0, fmt(C_COMMENT));
                return (job, 1);
            }
        },
        2 => {
            directive(&mut job, 0);
            return (job, if continued { 2 } else { 0 });
        }
        _ => {
            let ws = b.iter().take_while(|x| **x == b' ' || **x == b'\t').count();
            if b.get(ws) == Some(&b'#') {
                directive(&mut job, 0);
                return (job, if continued { 2 } else { 0 });
            }
        }
    }
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            job.append(&line[i..], 0.0, fmt(C_COMMENT));
            break;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            match line[i + 2..].find("*/") {
                Some(e) => {
                    let j = i + 2 + e + 2;
                    job.append(&line[i..j], 0.0, fmt(C_COMMENT));
                    i = j;
                    continue;
                }
                None => {
                    job.append(&line[i..], 0.0, fmt(C_COMMENT));
                    return (job, 1);
                }
            }
        }
        if c == b'"' || c == b'\'' {
            let j = quoted_end(line, i, c);
            job.append(&line[i..j], 0.0, fmt(C_STRING));
            i = j;
            continue;
        }
        if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'.' || b[j] == b'_') {
                j += 1;
            }
            job.append(&line[i..j], 0.0, fmt(C_NUMBER));
            i = j;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            let word = &line[i..j];
            let call = line[j..].trim_start_matches([' ', '\t']).starts_with('(');
            let color = if C_KEYWORDS.contains(&word) {
                C_MNEMONIC
            } else if C_TYPES.contains(&word) {
                C_REGISTER
            } else if C_CONSTANTS.contains(&word) {
                C_NUMBER
            } else if call {
                C_LABEL
            } else {
                C_TEXT
            };
            job.append(word, 0.0, fmt(color));
            i = j;
            continue;
        }
        let len = line[i..].chars().next().map_or(1, char::len_utf8);
        job.append(&line[i..i + len], 0.0, fmt(C_TEXT));
        i += len;
    }
    (job, 0)
}

/// Plain text (notes, settings files).
fn highlight_plain(text: &str, font: FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(text, 0.0, TextFormat { font_id: font, color: C_TEXT, ..Default::default() });
    job
}

/// The line colouring of a language that carries state from line to line
/// (C, BASIC), for the Editor's incremental colouring (U7.4).
pub fn highlight_line_for(lang: Lang, state: u8, line: &str, font: FontId) -> (LayoutJob, u8) {
    match lang {
        Lang::C => highlight_c_line(state, line, font),
        Lang::Basic => highlight_basic_line(state, line, font),
        _ => (highlight_for(lang, line, font), 0),
    }
}

/// The colouring for a language.
pub fn highlight_for(lang: Lang, text: &str, font: FontId) -> LayoutJob {
    match lang {
        Lang::Asm => highlight(text, font),
        Lang::C => highlight_c(text, font),
        Lang::Basic => highlight_basic(text, font),
        Lang::Text => highlight_plain(text, font),
    }
}

/// The same file (the same path, or the same file reached another way).
pub(super) fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

fn under_project(path: &Path, dir: &Path) -> bool {
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    path.strip_prefix(dir).is_ok_and(|rel| !rel.components().any(|c| c == std::path::Component::ParentDir))
        || matches!((dir.canonicalize(), path.canonicalize()), (Ok(root), Ok(file)) if file.starts_with(&root))
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// One open document: a file or an untitled text, with its own text,
/// saved text, cursor, find bar, scroll and undo (egui keeps the last two
/// by the document's id).
pub struct Doc {
    id: u64,
    /// The text, its cursors, undo and scroll (U7.1's CodeView).
    code: CodeState,
    /// `dirty()` for the text's version and the saved text.
    dirty_cache: std::cell::Cell<Option<(u64, bool)>>,
    path: Option<PathBuf>,
    saved_text: String,
    /// An untitled text's name ("Untitled 2").
    label: String,
    /// Save offers this file first (an AI proposal for a file whose tab
    /// has other changes).
    suggest: Option<PathBuf>,
    result: Option<Result<z80_asm::Assembly, Vec<z80_asm::AsmError>>>,
    jump_to: Option<usize>,
    status: String,
    /// Ctrl+F and Ctrl+G (U1-9).
    find: Find,
    /// Text to select and show (a match): byte range.
    select: Option<(usize, usize)>,
    /// The editor's cursor (byte), as of the last frame.
    cursor: usize,
    /// The language service's errors by line, for the gutter (U7.3b).
    lang_errors: HashMap<usize, Vec<String>>,
    /// An untitled text's language chosen in the status line (U7.3c;
    /// None: detected from the text). A file's comes from its name.
    pub lang_choice: Option<Lang>,
    /// [`Lang::sniff`] of the text at this version (untitled tabs).
    sniffed: std::cell::Cell<Option<(u64, Lang)>>,
    /// Word wrap (U7.4; View menu, Alt+Z; kept with the session).
    pub wrap: bool,
}

/// The answer to "Save the changes to …?" when a tab closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAnswer {
    Save,
    Discard,
    Cancel,
}

/// The answer to "Save before building?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildAnswer {
    Save,
    BuildAnyway,
    Cancel,
}

/// A list to choose from with a field (Ctrl+P, Ctrl+Shift+O).
#[derive(Default)]
struct Picker {
    query: String,
    selected: usize,
    focus: bool,
}

/// Find in files (Ctrl+Shift+F).
#[derive(Default)]
struct FindInFiles {
    open: bool,
    query: String,
    focus: bool,
    hits: Vec<nav::Hit>,
    more: bool,
    /// The query the hits are for.
    searched: String,
    had_keys: bool,
    /// Match case, whole words, regular expression.
    opts: FindOpts,
    searched_opts: FindOpts,
    /// Replace in files (U7.1): the text, the preview (every change, each
    /// to be made or not) and what it is for.
    replace: Option<String>,
    preview: Vec<nav::FileChanges>,
    preview_more: bool,
    preview_for: Option<(String, FindOpts, String)>,
    /// The last replace: (tab, its text's version after), for Undo.
    undo: Vec<(u64, u64)>,
    status: String,
    error: Option<String>,
}

/// How the views of a split Editor are laid out (U7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitLayout {
    /// Side by side.
    Row,
    /// Top and bottom.
    Column,
    /// Two on top, one or two below (three or four views).
    Grid,
}

impl SplitLayout {
    fn key(self) -> &'static str {
        match self {
            SplitLayout::Row => "row",
            SplitLayout::Column => "column",
            SplitLayout::Grid => "grid",
        }
    }
    fn from_key(k: &str) -> Option<SplitLayout> {
        Some(match k {
            "row" => SplitLayout::Row,
            "column" => SplitLayout::Column,
            "grid" => SplitLayout::Grid,
            _ => return None,
        })
    }
}

/// One view of the split Editor (U7.2, U7.4): its tab, and its own view
/// state (cursors, scroll, folds) while another view of the same tab has
/// the tab's own (`None`: this view has it). The view in front always has
/// its tab's own, so the toolbar, keys and the service act on what it
/// shows.
pub struct Pane {
    pub tab: u64,
    view: Option<code::ViewState>,
}

/// The Editor split into 2 to 4 views (U7.2: two; U7.4: up to four, side
/// by side, top and bottom or in a grid, with draggable dividers).
pub struct Split {
    pub panes: Vec<Pane>,
    /// The view of the tab in front.
    pub front: usize,
    pub layout: SplitLayout,
    /// The dividers: fractions of the width (columns) and of the height
    /// (rows), in order.
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
}

/// At most this many views (U7.4).
pub const MAX_VIEWS: usize = 4;

/// `n - 1` dividers from `v` when they fit (increasing, inside), else
/// equal parts.
fn fracs(v: &[f32], n: usize) -> Vec<f32> {
    let ok = v.len() + 1 == n && v.windows(2).all(|w| w[0] < w[1]) && v.iter().all(|x| *x > 0.0 && *x < 1.0);
    if ok { v.to_vec() } else { (1..n).map(|i| i as f32 / n as f32).collect() }
}

/// A divider between views: its strip, whether it moves along x, which
/// fraction it is.
#[derive(Clone, Copy, Debug)]
struct Divider {
    rect: egui::Rect,
    vertical: bool,
    index: usize,
}

/// The layout a split really has in `area`: a pane narrower than
/// [`SPLIT_STACK_W`] stacks its views; two views make no grid.
fn real_layout(area: egui::Rect, n: usize, layout: SplitLayout) -> SplitLayout {
    if area.width() < SPLIT_STACK_W {
        SplitLayout::Column
    } else if n < 3 && layout == SplitLayout::Grid {
        SplitLayout::Row
    } else {
        layout
    }
}

/// The views' rectangles and the dividers between them (`gap` wide).
fn pane_rects(area: egui::Rect, n: usize, layout: SplitLayout, xs: &[f32], ys: &[f32], gap: f32) -> (Vec<egui::Rect>, Vec<Divider>) {
    use egui::{Rect, pos2};
    let layout = real_layout(area, n, layout);
    let cut = |a: f32, len: f32, f: &[f32]| -> Vec<(f32, f32)> {
        let mut edges = vec![a];
        edges.extend(f.iter().map(|x| (a + x * len).round()));
        edges.push(a + len);
        let last = edges.len() - 2;
        edges.windows(2).enumerate().map(|(i, w)| (w[0] + if i == 0 { 0.0 } else { gap / 2.0 }, w[1] - if i == last { 0.0 } else { gap / 2.0 })).collect()
    };
    let mut rects = Vec::new();
    let mut divs = Vec::new();
    match layout {
        SplitLayout::Row => {
            let f = fracs(xs, n);
            for (a, b) in cut(area.left(), area.width(), &f) {
                rects.push(Rect::from_min_max(pos2(a, area.top()), pos2(b, area.bottom())));
            }
            for (i, w) in rects.windows(2).enumerate() {
                divs.push(Divider { rect: Rect::from_min_max(pos2(w[0].right(), area.top()), pos2(w[1].left(), area.bottom())), vertical: true, index: i });
            }
        }
        SplitLayout::Column => {
            let f = fracs(ys, n);
            for (a, b) in cut(area.top(), area.height(), &f) {
                rects.push(Rect::from_min_max(pos2(area.left(), a), pos2(area.right(), b)));
            }
            for (i, w) in rects.windows(2).enumerate() {
                divs.push(Divider { rect: Rect::from_min_max(pos2(area.left(), w[0].bottom()), pos2(area.right(), w[1].top())), vertical: false, index: i });
            }
        }
        SplitLayout::Grid => {
            let fx = fracs(&xs[..xs.len().min(1)], 2);
            let fy = fracs(&ys[..ys.len().min(1)], 2);
            let cols = cut(area.left(), area.width(), &fx);
            let rows = cut(area.top(), area.height(), &fy);
            let cell = |c: (f32, f32), r: (f32, f32)| Rect::from_min_max(pos2(c.0, r.0), pos2(c.1, r.1));
            rects.push(cell(cols[0], rows[0]));
            rects.push(cell(cols[1], rows[0]));
            if n == 3 {
                rects.push(cell((area.left(), area.right()), rows[1]));
            } else {
                rects.push(cell(cols[0], rows[1]));
                rects.push(cell(cols[1], rows[1]));
            }
            let bottom = if n == 3 { rows[0].1 } else { area.bottom() };
            divs.push(Divider { rect: Rect::from_min_max(pos2(cols[0].1, area.top()), pos2(cols[1].0, bottom)), vertical: true, index: 0 });
            divs.push(Divider { rect: Rect::from_min_max(pos2(area.left(), rows[0].1), pos2(area.right(), rows[1].0)), vertical: false, index: 0 });
        }
    }
    (rects, divs)
}

/// The folding rules of a language (U7.2).
pub fn fold_lang(l: Lang) -> code::FoldLang {
    match l {
        Lang::Asm => code::FoldLang::Asm,
        Lang::C => code::FoldLang::C,
        Lang::Basic => code::FoldLang::Basic,
        Lang::Text => code::FoldLang::None,
    }
}

/// Narrower than this, a split stacks its views (U7.2).
const SPLIT_STACK_W: f32 = 640.0;
/// Narrower than this, a view has no minimap (U7.2).
const MINIMAP_MIN_W: f32 = 500.0;

/// The Editor (U7.0): tabs of files and untitled texts in asm, C and
/// BASIC; quick open, find in files, symbols, history.
pub struct Assembler {
    pub open: bool,
    docs: Vec<Doc>,
    active: usize,
    /// Tab ids, most recently used first.
    mru: Vec<u64>,
    next_id: u64,
    next_untitled: u32,
    show_listing: bool,
    /// The source debugger's marks for the file in front (set before `ui`).
    pub gutter: Option<Gutter>,
    /// The game project's folder (set before `ui`): Ctrl+P, find in files,
    /// the Build buttons.
    pub project_dir: Option<PathBuf>,
    recent: Vec<PathBuf>,
    /// Tabs to close; a changed one asks first.
    close_queue: Vec<u64>,
    /// The tab "Save the changes?" is about.
    asking: Option<u64>,
    quick: Option<Picker>,
    symbol_pick: Option<Picker>,
    fif: FindInFiles,
    /// Cursor history (Alt+Left / Alt+Right): (tab, byte).
    back: Vec<(u64, usize)>,
    fwd: Vec<(u64, usize)>,
    /// Ctrl+Tab held: the place in the MRU list.
    walk: Option<usize>,
    /// For the studio: build (true: and run), show a file in the Files
    /// tree, bring the tab to the front.
    pub want_build: Option<bool>,
    pub want_reveal: Option<PathBuf>,
    /// S6: "What would moving this save?" from the right-click menu: the
    /// file, the word clicked and its line (0-based).
    pub want_move: Option<(Option<PathBuf>, String, usize)>,
    pub want_focus: bool,
    /// U1.3 (`ui/swap.rs`): the ⇄ button in the tab strip (its tooltip;
    /// set by the studio every frame) and its click.
    pub swap_button: Option<String>,
    pub want_swap: bool,
    /// "Save before building?": Build & Run or Build, and the tabs.
    build_prompt: Option<(bool, Vec<u64>)>,
    /// The next build was answered for: no question.
    pub build_unchecked: bool,
    files_cache: Option<(PathBuf, Instant, Vec<PathBuf>)>,
    /// The language service (U7.3; `FERRITE_EDITOR_DEMO=1`: the demo).
    provider: Box<dyn CodeProvider>,
    /// The demo provider is in use instead of the language service.
    demo_provider: bool,
    /// The language service (U7.3b, `ui::code::lang`, on its worker
    /// thread) and what the Editor shows of it (`assembler/lang_ui.rs`).
    lang: code::lang::LangService,
    lang_ui: lang_ui::LangUi,
    /// Autosave: when the clock last started, and the unsaved texts then.
    autosave_clock: f64,
    autosave_stamp: u64,
    /// A tab being dragged to a new place: (from, to).
    tab_drag: Option<(usize, usize)>,
    /// The tab in front changed by a click or a key: its text gets the
    /// keyboard.
    focus_code: bool,
    /// Split views (U7.2, Ctrl+\).
    pub split: Option<Split>,
    /// The minimap (U7.2; a setting, kept with the session).
    pub minimap: bool,
    /// Where the views were last frame: the editor's area and each side
    /// (a tab dropped there goes to that side).
    editor_rect: egui::Rect,
    view_rects: Vec<egui::Rect>,
}

const MAX_RECENT: usize = 20;
const MAX_HISTORY: usize = 100;
const MAX_HITS: usize = 2000;

impl Doc {
    fn new(id: u64, path: Option<PathBuf>, saved_text: String, source: String, label: String) -> Doc {
        let code = CodeState::new(&source);
        let mut d = Doc {
            id,
            code,
            dirty_cache: std::cell::Cell::new(None),
            path,
            saved_text,
            label,
            suggest: None,
            result: None,
            jump_to: None,
            status: String::new(),
            find: Find::default(),
            select: None,
            cursor: 0,
            lang_errors: HashMap::new(),
            lang_choice: None,
            sniffed: std::cell::Cell::new(None),
            wrap: false,
        };
        let l = d.lang();
        d.code.set_fold_lang(fold_lang(l));
        d
    }

    fn dirty(&self) -> bool {
        let v = self.code.buf.version();
        if let Some((cv, d)) = self.dirty_cache.get()
            && cv == v
        {
            return d;
        }
        // (The untouched example is not work to lose: a first Edit source
        // or lesson opens its file over it, U3.)
        let d = self.text() != self.saved_text && !(self.path.is_none() && self.text() == EXAMPLE);
        self.dirty_cache.set(Some((v, d)));
        d
    }

    /// The text.
    pub fn text(&self) -> &str {
        self.code.text()
    }

    /// Replace the text (one undo step).
    fn set_text(&mut self, text: &str) {
        self.code.set_text(text, clock());
    }

    /// Add text at the end (one undo step).
    fn append(&mut self, text: &str) {
        self.code.append(text, clock());
    }

    fn set_saved(&mut self, text: String) {
        self.saved_text = text;
        self.dirty_cache.set(None);
    }

    /// The tab's name.
    pub fn name(&self) -> String {
        self.path.as_deref().map_or_else(|| self.label.clone(), file_name)
    }

    /// The tab's language: a file's by its name; an untitled text's as
    /// chosen, else detected from the text (U7.3c; a new or nearly empty
    /// text is assembler, the Editor's default, until there is enough to
    /// tell).
    pub fn lang(&self) -> Lang {
        if self.path.is_some() {
            return Lang::of(self.path.as_deref());
        }
        if let Some(l) = self.lang_choice {
            return l;
        }
        let v = self.code.buf.version();
        if let Some((sv, l)) = self.sniffed.get()
            && sv == v
        {
            return l;
        }
        let text = self.text();
        let l = match Lang::sniff(text) {
            Lang::Text if text.lines().filter(|l| !l.trim().is_empty()).take(3).count() < 3 => Lang::Asm,
            l => l,
        };
        self.sniffed.set(Some((v, l)));
        l
    }

    /// Choose an untitled text's language (None: detect it).
    pub fn set_lang_choice(&mut self, l: Option<Lang>) {
        self.lang_choice = l;
        let l = self.lang();
        self.code.set_fold_lang(fold_lang(l));
    }

    fn edit_id(&self) -> egui::Id {
        egui::Id::unique(("ferrite-editor", self.id))
    }

    /// The next (`forward`) or previous match from the one shown, or from
    /// the cursor: selected and scrolled to.
    fn find_step(&mut self, forward: bool) {
        let m = self.matches();
        if m.is_empty() {
            self.find.current = None;
            return;
        }
        let n = m.len();
        let i = match self.find.current.filter(|&i| i < n) {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => m.iter().position(|r| r.0 >= self.cursor).unwrap_or(0),
            None => m.iter().rposition(|r| r.0 < self.cursor).unwrap_or(n - 1),
        };
        self.find.current = Some(i);
        self.select = Some(m[i]);
    }

    /// The find bar's matches in the text (kept until the text, the query
    /// or the options change).
    fn matches(&mut self) -> Arc<Vec<(usize, usize)>> {
        let v = self.code.buf.version();
        if let Some((cv, q, o, m)) = &self.find.cache
            && *cv == v
            && *q == self.find.query
            && *o == self.find.opts
        {
            return m.clone();
        }
        let (m, err) = match Matcher::new(&self.find.query, self.find.opts) {
            Ok(m) => (m.find(self.text(), MAX_MATCHES), None),
            Err(e) => (Vec::new(), Some(e)),
        };
        let m = Arc::new(m);
        self.find.error = err;
        self.find.cache = Some((v, self.find.query.clone(), self.find.opts, m.clone()));
        m
    }

    /// Replace: the match selected is replaced and the next one shown;
    /// else the next one is shown.
    fn replace_one(&mut self) {
        let with = self.find.replace.clone().unwrap_or_default();
        let m = self.matches();
        let s = self.code.cursors.primary();
        let (a, b) = (self.code.buf.offset(s.start()), self.code.buf.offset(s.end()));
        if m.contains(&(a, b))
            && let Ok(matcher) = Matcher::new(&self.find.query, self.find.opts)
        {
            let rep = matcher.replacement(self.text(), a, b, &with);
            self.code.change(&[(s.start(), s.end(), rep)], code::Kind::Other, clock(), None);
            self.code.history.seal();
            self.cursor = self.code.caret_offset();
            self.find.current = None;
        }
        self.find_step(true);
    }

    /// Replace all: one undo step; how many.
    fn replace_all(&mut self) -> usize {
        let with = self.find.replace.clone().unwrap_or_default();
        let Ok(matcher) = Matcher::new(&self.find.query, self.find.opts) else { return 0 };
        let m = self.matches();
        let changes: Vec<(Pos, Pos, String)> = m
            .iter()
            .map(|&(a, b)| (self.code.buf.pos_at(a), self.code.buf.pos_at(b), matcher.replacement(self.text(), a, b, &with)))
            .collect();
        let keep = self.code.cursors.clone();
        self.code.change(&changes, code::Kind::Other, clock(), Some(keep));
        self.code.history.seal();
        self.find.current = None;
        self.status = match changes.len() {
            0 => "Nothing to replace".into(),
            n => format!("Replaced {n} match{} (one undo: Ctrl+Z)", if n == 1 { "" } else { "es" }),
        };
        changes.len()
    }

    /// "3 of 12", "not found".
    fn find_count(&mut self) -> String {
        let n = self.matches().len();
        if let Some(e) = &self.find.error {
            return format!("✖ {e}");
        }
        match (n, self.find.current) {
            (0, _) if self.find.query.is_empty() => String::new(),
            (0, _) => "not found".into(),
            (n, Some(i)) if i < n => format!("{} of {n}", i + 1),
            (n, _) => format!("{n} found"),
        }
    }

    /// The byte where `line` (1-based) starts.
    fn line_start(&self, line: usize) -> usize {
        self.code.buf.offset(Pos::new(line.saturating_sub(1), 0))
    }

    /// Line and column (1-based) of the cursor.
    fn line_col(&self) -> (usize, usize) {
        let p = self.code.buf.pos_at(self.cursor.min(self.code.buf.len()));
        (p.line + 1, self.code.buf.char_col(p) + 1)
    }

    /// Select and show bytes `a..b` (clamped to the text).
    fn show_range(&mut self, a: usize, b: usize) {
        let fix = |x: usize| {
            let t = self.text();
            let x = x.min(t.len());
            (0..=x).rev().find(|&i| t.is_char_boundary(i)).unwrap_or(0)
        };
        let (a, b) = (fix(a), fix(b));
        self.select = Some((a, b.max(a)));
        self.cursor = b.max(a);
    }

    /// Compile a BASIC text with zxc (the `rom` profile: it runs from
    /// BASIC and returns to it) into an assembly with the image and entry.
    fn compile_basic(&self) -> Result<z80_asm::Assembly, Vec<z80_asm::AsmError>> {
        let dir = self.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
        let name = self.path.as_ref().and_then(|p| p.file_name()).map_or("program.bas".into(), |n| n.to_string_lossy().into_owned());
        let read = move |n: &str, _system: bool| std::fs::read_to_string(dir.join(n)).ok();
        match zxc::build_basic(&[zxc::SourceFile::new(&name, self.text())], &[], &read, &zxc::Options::default()) {
            Ok(b) => {
                let mut a = b.assembly.clone();
                a.chunks = b.image();
                a.entry = Some(b.entry);
                Ok(a)
            }
            Err(es) => Err(es
                .iter()
                .map(|e| {
                    // `file:line:col: error: message` (and `note:` lines).
                    let mut it = e.splitn(4, ':');
                    let (f, l, c, m) = (it.next(), it.next(), it.next(), it.next());
                    match (f, l.and_then(|x| x.trim().parse().ok()), c.and_then(|x| x.trim().parse().ok()), m) {
                        (Some(f), Some(line), Some(column), Some(m)) if f == name => {
                            z80_asm::AsmError { line, column, message: m.trim().to_string() }
                        }
                        _ => z80_asm::AsmError { line: 1, column: 1, message: e.clone() },
                    }
                })
                .collect()),
        }
    }

    fn assemble(&mut self, symbols: &mut Symbols) -> Option<z80_asm::Assembly> {
        let dir = self.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
        let loader = move |name: &str| std::fs::read(dir.join(name)).ok();
        // (BASIC, a file's or an untitled text's, is compiled with zxc.)
        let r = if self.lang() == Lang::Basic { self.compile_basic() } else { z80_asm::assemble_with(self.text(), &loader) };
        let out = match &r {
            Ok(a) => {
                let bytes: usize = a.chunks.iter().map(|(_, b)| b.len()).sum();
                let range = match (a.chunks.first(), a.chunks.last()) {
                    (Some((s, _)), Some((e, b))) => {
                        format!(" at ${s:04X}-${:04X}", e.wrapping_add(b.len() as u16).wrapping_sub(1))
                    }
                    _ => String::new(),
                };
                let entry = a.entry.or(a.chunks.first().map(|c| c.0));
                self.status = format!(
                    "OK: {bytes} bytes{range}{}, {} symbols",
                    entry.map(|e| format!(", entry ${e:04X}")).unwrap_or_default(),
                    a.symbols.len()
                );
                symbols.set_source("assembler", a.symbols.clone());
                Some(a.clone())
            }
            Err(e) => {
                self.status = format!("{} error{}", e.len(), if e.len() == 1 { "" } else { "s" });
                if let Some(first) = e.first() {
                    self.jump_to = Some(first.line);
                }
                None
            }
        };
        self.result = Some(r);
        out
    }

    fn save_to(&mut self, path: PathBuf) -> bool {
        match std::fs::write(&path, self.text()) {
            Ok(()) => {
                self.set_saved(self.text().to_string());
                self.status = format!("Saved {}", path.display());
                self.path = Some(path);
                // (The file's name gives the language now.)
                self.lang_choice = None;
                self.suggest = None;
                true
            }
            Err(e) => {
                self.status = format!("{}: {e}", path.display());
                false
            }
        }
    }

    /// Save to its file, or ask where (an untitled text). False when not
    /// saved.
    fn save_or_ask(&mut self) -> bool {
        match self.path.clone() {
            Some(p) => self.save_to(p),
            None => {
                let mut d = rfd::FileDialog::new()
                    .add_filter("Assembler source", &["asm"])
                    .add_filter("C source", &["c", "h"])
                    .add_filter("BASIC source", &["bas"]);
                d = match &self.suggest {
                    Some(p) => {
                        let d = d.set_file_name(file_name(p));
                        match p.parent() {
                            Some(dir) => d.set_directory(dir),
                            None => d,
                        }
                    }
                    None => d.set_file_name("program.asm"),
                };
                match d.save_file() {
                    Some(p) => self.save_to(p),
                    None => false,
                }
            }
        }
    }
}

impl Assembler {
    fn empty() -> Assembler {
        Assembler {
            open: false,
            docs: Vec::new(),
            active: 0,
            mru: Vec::new(),
            next_id: 1,
            next_untitled: 1,
            show_listing: false,
            gutter: None,
            project_dir: None,
            recent: Vec::new(),
            close_queue: Vec::new(),
            asking: None,
            quick: None,
            symbol_pick: None,
            fif: FindInFiles::default(),
            back: Vec::new(),
            fwd: Vec::new(),
            walk: None,
            want_build: None,
            want_reveal: None,
            want_move: None,
            want_focus: false,
            swap_button: None,
            want_swap: false,
            build_prompt: None,
            build_unchecked: false,
            files_cache: None,
            provider: if std::env::var_os("FERRITE_EDITOR_DEMO").is_some_and(|v| v == "1") {
                Box::new(code::DemoProvider::default())
            } else {
                Box::new(code::NoProvider)
            },
            demo_provider: std::env::var_os("FERRITE_EDITOR_DEMO").is_some_and(|v| v == "1"),
            lang: code::lang::LangService::new(),
            lang_ui: lang_ui::LangUi::default(),
            autosave_clock: 0.0,
            autosave_stamp: 1,
            tab_drag: None,
            focus_code: false,
            split: None,
            minimap: true,
            editor_rect: egui::Rect::NOTHING,
            view_rects: Vec::new(),
        }
    }

    /// The Editor at start-up (the app, and headless runs since U7.3c, so
    /// their scripts see what the app would): the last session (its tabs,
    /// U7.0), else, from before tabs, the assembler's file and the
    /// autosaved buffer (the data folder's `assembler.asm`).
    pub fn at_start(cfg: &crate::config::Config) -> Assembler {
        let data = crate::config::project_dirs().map(|d| d.data_dir().to_path_buf());
        match &data {
            Some(d) if cfg.ui.editor.saved => Assembler::restore(&cfg.ui.editor, d),
            _ => {
                let autosave = data.as_ref().and_then(|d| std::fs::read_to_string(d.join("assembler.asm")).ok());
                Assembler::new(cfg.ui.asm_file.clone(), autosave)
            }
        }
    }

    /// The first session (and settings from before tabs): the autosaved
    /// buffer, else the last file, else the example.
    pub fn new(path: Option<PathBuf>, autosave: Option<String>) -> Assembler {
        let mut a = Assembler::empty();
        let file_text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let path = path.filter(|_| file_text.is_some() || autosave.is_some());
        let saved_text = file_text.clone().unwrap_or_default();
        let source = autosave.or(file_text).unwrap_or_else(|| EXAMPLE.to_string());
        let label = a.untitled_name();
        a.push_doc(path, saved_text, source, label);
        a
    }

    /// The tabs of the last session (`EditorCfg`); unsaved text from the
    /// autosave files in `data`'s `editor/` folder.
    pub fn restore(cfg: &EditorCfg, data: &Path) -> Assembler {
        let mut a = Assembler::empty();
        let dir = data.join("editor");
        a.recent = cfg.recent.clone();
        a.minimap = !cfg.no_minimap;
        // The session's tab -> its tab now (a tab whose file is gone is not
        // restored).
        let mut ids: Vec<Option<u64>> = Vec::new();
        for t in &cfg.tabs {
            let file_text = t.path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
            let auto = t.autosave.as_ref().filter(|n| !n.contains(['/', '\\'])).and_then(|n| std::fs::read_to_string(dir.join(n)).ok());
            ids.push(None);
            if t.path.is_some() && file_text.is_none() && auto.is_none() {
                // The file is gone and nothing was unsaved.
                continue;
            }
            let saved = file_text.unwrap_or_default();
            let source = auto.unwrap_or_else(|| saved.clone());
            let label = match &t.label {
                Some(l) => l.clone(),
                None => a.untitled_name(),
            };
            if let Some(n) = t.label.as_deref().and_then(|l| l.strip_prefix("Untitled ")).and_then(|n| n.parse::<u32>().ok()) {
                a.next_untitled = a.next_untitled.max(n + 1);
            }
            let i = a.push_doc(t.path.clone(), saved, source, label);
            if t.path.is_none()
                && let Some(l) = t.lang.as_deref().and_then(Lang::from_key)
            {
                a.docs[i].set_lang_choice(Some(l));
            }
            a.docs[i].code.restore_folds(&t.folds);
            a.docs[i].wrap = t.wrap;
            a.docs[i].show_range(t.cursor, t.cursor);
            *ids.last_mut().unwrap() = Some(a.docs[i].id);
        }
        if !a.docs.is_empty() {
            let active = cfg.active.min(a.docs.len() - 1);
            a.activate(active);
        }
        // U7.2, U7.4: the split.
        if let Some(sc) = &cfg.split
            && let Some(front) = a.doc().map(|d| d.id)
        {
            // The views: U7.4's list, else U7.2's two (the front's, the other).
            let views: Vec<crate::config::EditorViewCfg> = if sc.views.len() >= 2 {
                sc.views.clone()
            } else {
                let mut two = vec![
                    crate::config::EditorViewCfg { tab: cfg.active.min(cfg.tabs.len().saturating_sub(1)), cursor: 0, folds: Vec::new() },
                    crate::config::EditorViewCfg { tab: sc.other, cursor: sc.cursor, folds: sc.folds.clone() },
                ];
                if sc.front_second {
                    two.swap(0, 1);
                }
                two
            };
            let front_k = if sc.views.len() >= 2 { sc.front.min(views.len() - 1) } else { usize::from(sc.front_second) };
            let mut panes: Vec<(u64, &crate::config::EditorViewCfg)> = Vec::new();
            for v in views.iter().take(MAX_VIEWS) {
                if let Some(Some(id)) = ids.get(v.tab).copied() {
                    panes.push((id, v));
                }
            }
            if panes.len() >= 2 && panes.get(front_k).is_some_and(|p| p.0 == front) {
                let layout = SplitLayout::from_key(&sc.layout).unwrap_or(if sc.side_by_side { SplitLayout::Row } else { SplitLayout::Column });
                let mut split = Split { panes: Vec::new(), front: front_k, layout, xs: sc.xs.clone(), ys: sc.ys.clone() };
                // The view in front has its tab's own state; the first view of
                // each other tab too; the rest their own (cursor and folds).
                for (k, (id, v)) in panes.iter().enumerate() {
                    let owner = if *id == front { k == front_k } else { !panes[..k].iter().any(|p| p.0 == *id) };
                    let view = (!owner).then(|| {
                        let i = a.index_of(*id).unwrap();
                        let d = &mut a.docs[i];
                        let mut vs = d.code.view_copy();
                        d.code.swap_view(&mut vs);
                        d.code.folds = code::Folds::default();
                        d.code.restore_folds(&v.folds);
                        let p = d.code.buf.pos_at(v.cursor.min(d.code.buf.len()));
                        d.code.set_caret(p);
                        d.code.reveal(true);
                        d.code.swap_view(&mut vs);
                        vs
                    });
                    split.panes.push(Pane { tab: *id, view });
                }
                a.split = Some(split);
            }
        }
        a
    }

    /// Ctrl+\ (U7.2): split the Editor (the tab in front on both sides,
    /// each with its own cursors and scroll); again: one view.
    pub fn toggle_split(&mut self) {
        if self.split.take().is_some() {
            self.focus_code = true;
            return;
        }
        let Some(d) = self.docs.get(self.active) else { return };
        let panes = vec![Pane { tab: d.id, view: None }, Pane { tab: d.id, view: Some(d.code.view_copy()) }];
        self.split = Some(Split { panes, front: 0, layout: SplitLayout::Row, xs: Vec::new(), ys: Vec::new() });
        self.show();
    }

    /// U7.4: word wrap in the tab in front (Alt+Z), on or off.
    pub fn toggle_wrap(&mut self) {
        if let Some(d) = self.docs.get_mut(self.active) {
            d.wrap = !d.wrap;
            d.code.reveal(false);
        }
        self.focus_code = true;
    }

    /// U7.4: one more view (up to four) of the tab in front; a fourth
    /// makes a 2x2 grid.
    pub fn add_view(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        let (id, v) = (d.id, d.code.view_copy());
        match &mut self.split {
            None => self.toggle_split(),
            Some(s) if s.panes.len() < MAX_VIEWS => {
                s.panes.push(Pane { tab: id, view: Some(v) });
                s.xs.clear();
                s.ys.clear();
                if s.panes.len() == MAX_VIEWS {
                    s.layout = SplitLayout::Grid;
                }
            }
            Some(_) => {}
        }
        self.show();
        self.focus_code = true;
    }

    /// U7.4: lay the views out side by side, top and bottom, or in a grid.
    pub fn set_split_layout(&mut self, l: SplitLayout) {
        if let Some(s) = &mut self.split {
            s.layout = l;
            s.xs.clear();
            s.ys.clear();
        }
        self.focus_code = true;
    }

    /// Make view `k` have its tab's own view state (swapped with the view
    /// that had it).
    fn own_view(&mut self, k: usize) {
        let Some(s) = &mut self.split else { return };
        let Some(mut v) = s.panes.get_mut(k).and_then(|p| p.view.take()) else { return };
        let t = s.panes[k].tab;
        let Some(i) = self.docs.iter().position(|d| d.id == t) else { return };
        self.docs[i].code.swap_view(&mut v);
        // The view that had it keeps its state as its own (none: dropped).
        if let Some(j) = s.panes.iter().enumerate().position(|(j, p)| j != k && p.tab == t && p.view.is_none()) {
            s.panes[j].view = Some(v);
        }
    }

    /// View `k` shows tab `tab` (a tab dropped on it, the tab in front
    /// changed): the tab it showed keeps its own state in another view of
    /// it; the new one gets a copy when another view already shows it.
    fn retarget_view(&mut self, k: usize, tab: u64) {
        let Some(s) = &mut self.split else { return };
        let Some(old) = s.panes.get(k).map(|p| p.tab) else { return };
        if old == tab {
            return;
        }
        if s.panes[k].view.take().is_none()
            && let Some(j) = s.panes.iter().enumerate().position(|(j, p)| j != k && p.tab == old)
            && let Some(mut v) = s.panes[j].view.take()
            && let Some(i) = self.docs.iter().position(|d| d.id == old)
        {
            self.docs[i].code.swap_view(&mut v);
        }
        s.panes[k].tab = tab;
        let shown = s.panes.iter().enumerate().any(|(j, p)| j != k && p.tab == tab);
        s.panes[k].view = if shown { self.docs.iter().find(|d| d.id == tab).map(|d| d.code.view_copy()) } else { None };
    }

    /// U7.4: view `k` comes to the front (a click in it, Ctrl+1..4): its
    /// tab is the one in front, with the keys.
    pub fn focus_view(&mut self, k: usize) {
        let Some(s) = &self.split else { return };
        if k >= s.panes.len() {
            return;
        }
        let tab = s.panes[k].tab;
        self.own_view(k);
        if let Some(s) = &mut self.split {
            s.front = k;
        }
        if let Some(i) = self.index_of(tab) {
            self.active = i;
            self.mru.retain(|x| *x != tab);
            self.mru.insert(0, tab);
        }
        self.focus_code = true;
    }

    /// U7.4: close view `k` (one left: no split).
    fn close_view(&mut self, k: usize) {
        let Some(s) = &mut self.split else { return };
        if k >= s.panes.len() {
            return;
        }
        let p = s.panes.remove(k);
        if p.view.is_none()
            && let Some(j) = s.panes.iter().position(|q| q.tab == p.tab)
            && let Some(mut v) = s.panes[j].view.take()
            && let Some(i) = self.docs.iter().position(|d| d.id == p.tab)
        {
            self.docs[i].code.swap_view(&mut v);
        }
        s.xs.clear();
        s.ys.clear();
        let front = if s.front == k { 0 } else if s.front > k { s.front - 1 } else { s.front };
        if s.panes.len() < 2 {
            let tab = s.panes.first().map(|p| p.tab);
            self.split = None;
            if let Some(i) = tab.and_then(|t| self.index_of(t)) {
                self.activate(i);
            }
            self.focus_code = true;
            return;
        }
        s.front = front;
        self.focus_view(front);
    }

    /// A tab dropped on the Editor's views (U7.2): onto the view in front,
    /// it comes to the front; onto another view, that view shows it; with
    /// one view, onto its far half, a split shows it there.
    pub fn drop_tab(&mut self, i: usize, at: egui::Pos2) {
        let Some(id) = self.docs.get(i).map(|d| d.id) else { return };
        let front = self.doc().map(|d| d.id);
        match &self.split {
            Some(s) => {
                let k = self.view_rects.iter().position(|r| r.contains(at)).unwrap_or(s.front);
                if k == s.front {
                    self.push_history();
                    self.activate(i);
                } else {
                    self.retarget_view(k, id);
                }
            }
            None => {
                let r = self.editor_rect;
                let far = if r.width() >= SPLIT_STACK_W { at.x > r.center().x } else { at.y > r.center().y };
                if far {
                    let view = (Some(id) == front).then(|| self.docs[self.active].code.view_copy());
                    let panes = vec![Pane { tab: self.docs[self.active].id, view: None }, Pane { tab: id, view }];
                    self.split = Some(Split { panes, front: 0, layout: SplitLayout::Row, xs: Vec::new(), ys: Vec::new() });
                } else {
                    self.push_history();
                    self.activate(i);
                }
            }
        }
        self.focus_code = true;
    }

    /// This session for the settings: the tabs, the one in front, the
    /// cursors; unsaved text goes to autosave files in `data`'s `editor/`
    /// folder (never into the user's files).
    pub fn session(&self, data: &Path) -> EditorCfg {
        let dir = data.join("editor");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with("tab-") && n.ends_with(".txt") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let tabs = self
            .docs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let autosave = (d.text() != d.saved_text).then(|| {
                    let n = format!("tab-{i}.txt");
                    let _ = std::fs::write(dir.join(&n), d.text());
                    n
                });
                EditorTabCfg {
                    path: d.path.clone(),
                    label: d.path.is_none().then(|| d.label.clone()),
                    cursor: d.cursor,
                    autosave,
                    folds: d.code.folds.starts(),
                    lang: d.path.is_none().then_some(d.lang_choice).flatten().map(|l| l.key().to_string()),
                    wrap: d.wrap,
                }
            })
            .collect();
        // U7.2, U7.4: the split: every view, its tab and own state.
        let split = self.split.as_ref().and_then(|s| {
            let mut views = Vec::new();
            for p in &s.panes {
                let tab = self.index_of(p.tab)?;
                let (cursor, folds) = match &p.view {
                    Some(v) => (self.docs[tab].code.buf.offset(v.cursors.primary().head), v.folds.starts()),
                    None => (self.docs[tab].code.caret_offset(), self.docs[tab].code.folds.starts()),
                };
                views.push(crate::config::EditorViewCfg { tab, cursor, folds });
            }
            // (U7.2's fields too: an older Ferrite reads two views.)
            let other = (0..s.panes.len()).find(|k| *k != s.front)?;
            let o = views[other].clone();
            Some(crate::config::EditorSplitCfg {
                other: o.tab,
                side_by_side: s.layout != SplitLayout::Column,
                front_second: s.front > other,
                cursor: o.cursor,
                folds: o.folds,
                views,
                front: s.front,
                layout: s.layout.key().to_string(),
                xs: s.xs.clone(),
                ys: s.ys.clone(),
            })
        });
        EditorCfg { saved: true, tabs, active: self.active, recent: self.recent.clone(), split, no_minimap: !self.minimap }
    }

    fn untitled_name(&mut self) -> String {
        let n = self.next_untitled;
        self.next_untitled += 1;
        format!("Untitled {n}")
    }

    /// Add a tab and bring it to the front; its index.
    fn push_doc(&mut self, path: Option<PathBuf>, saved: String, source: String, label: String) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.docs.push(Doc::new(id, path, saved, source, label));
        let i = self.docs.len() - 1;
        self.activate(i);
        i
    }

    fn activate(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        self.active = i;
        let id = self.docs[i].id;
        self.mru.retain(|x| *x != id);
        self.mru.insert(0, id);
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.docs.iter().position(|d| d.id == id)
    }

    fn find_doc(&self, path: &Path) -> Option<usize> {
        self.docs.iter().position(|d| d.path.as_deref() == Some(path)).or_else(|| {
            self.docs.iter().position(|d| d.path.as_deref().is_some_and(|p| same_file(p, path)))
        })
    }

    fn doc(&self) -> Option<&Doc> {
        self.docs.get(self.active)
    }

    fn doc_mut(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.active)
    }

    fn note_recent(&mut self, p: &Path) {
        self.recent.retain(|x| x != p);
        self.recent.insert(0, p.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }

    /// Where the cursor is: for the history.
    fn here(&self) -> Option<(u64, usize)> {
        self.doc().map(|d| (d.id, d.cursor))
    }

    /// Before a jump: remember where the cursor was (Alt+Left goes back).
    fn push_history(&mut self) {
        if let Some(h) = self.here() {
            if self.back.last() != Some(&h) {
                self.back.push(h);
            }
            if self.back.len() > MAX_HISTORY {
                self.back.remove(0);
            }
            self.fwd.clear();
        }
    }

    fn go_to_place(&mut self, (id, at): (u64, usize)) -> bool {
        let Some(i) = self.index_of(id) else { return false };
        self.activate(i);
        self.docs[i].show_range(at, at);
        self.focus_code = true;
        true
    }

    /// Alt+Left: back to where the cursor was before the last jump.
    pub fn nav_back(&mut self) {
        while let Some(p) = self.back.pop() {
            let here = self.here();
            if self.go_to_place(p) {
                self.fwd.extend(here);
                return;
            }
        }
    }

    /// Alt+Right: forward again.
    pub fn nav_forward(&mut self) {
        while let Some(p) = self.fwd.pop() {
            let here = self.here();
            if self.go_to_place(p) {
                self.back.extend(here);
                return;
            }
        }
    }

    /// The window is to be shown, its tab in front.
    fn show(&mut self) {
        self.open = true;
        self.want_focus = true;
    }

    /// The text in front takes the keys at the next frame (U1.3: the swap).
    pub fn focus_text(&mut self) {
        self.focus_code = true;
    }

    /// Ctrl+F: the find bar, with the keyboard.
    pub fn open_find(&mut self) {
        if let Some(d) = self.doc_mut() {
            d.find.open = true;
            d.find.focus = true;
        }
        self.show();
    }

    /// Ctrl+H: the find bar with the replace field.
    pub fn open_replace(&mut self) {
        if let Some(d) = self.doc_mut() {
            d.find.open = true;
            d.find.focus = true;
            if d.find.replace.is_none() {
                d.find.replace = Some(String::new());
            }
        }
        self.show();
    }

    /// Ctrl+G: the go-to-line field, with the keyboard.
    pub fn open_goto(&mut self) {
        if let Some(d) = self.doc_mut() {
            d.find.goto = Some(String::new());
            d.find.focus = true;
        }
        self.show();
    }

    /// Ctrl+P: go to a file.
    pub fn quick_open(&mut self) {
        self.symbol_pick = None;
        self.quick = Some(Picker { focus: true, ..Picker::default() });
        self.show();
    }

    /// Ctrl+Shift+O: go to a symbol in the file in front.
    pub fn goto_symbol(&mut self) {
        self.quick = None;
        self.symbol_pick = Some(Picker { focus: true, ..Picker::default() });
        self.ask_symbols();
        self.show();
    }

    /// Ctrl+Shift+F: find in the project's files.
    pub fn open_find_in_files(&mut self) {
        self.fif.open = true;
        self.fif.focus = true;
        self.show();
    }

    /// Ctrl+Tab (`forward`) / Ctrl+Shift+Tab: the next tab in most
    /// recently used order while Ctrl is held; it comes to the front when
    /// Ctrl is let go.
    pub fn mru_step(&mut self, forward: bool) {
        let n = self.mru.len();
        if n < 2 {
            return;
        }
        let k = self.walk.unwrap_or(0);
        self.walk = Some(if forward { (k + 1) % n } else { (k + n - 1) % n });
        self.show();
    }

    /// Ctrl let go after Ctrl+Tab: that tab to the front.
    pub fn commit_walk(&mut self) {
        if let Some(k) = self.walk.take()
            && let Some(&id) = self.mru.get(k)
            && let Some(i) = self.index_of(id)
        {
            self.push_history();
            self.activate(i);
            self.focus_code = true;
        }
    }

    /// The text in front ("" with no tab).
    pub fn text(&self) -> &str {
        self.doc().map_or("", |d| d.text())
    }

    /// The file in front.
    pub fn path(&self) -> Option<&Path> {
        self.doc().and_then(|d| d.path.as_deref())
    }

    /// The text in the editor.
    #[cfg(test)]
    pub fn source(&self) -> &str {
        self.text()
    }

    /// Show `path` at `line`: its tab, or a new one (never refused for
    /// other tabs' changes). Fails only when the file cannot be read.
    pub fn open_at(&mut self, path: &Path, line: usize) -> Result<(), String> {
        let i = match self.find_doc(path) {
            Some(i) => {
                if i != self.active {
                    self.push_history();
                }
                i
            }
            None => {
                let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
                self.push_history();
                let label = String::new();
                self.push_doc(Some(path.to_path_buf()), text.clone(), text, label)
            }
        };
        self.activate(i);
        self.note_recent(path);
        self.docs[i].jump_to = Some(line.max(1));
        self.show();
        Ok(())
    }

    /// An AI proposal to edit by hand: `path` with the proposed `text`,
    /// unsaved (Save writes it). Its file's tab gets it when that has no
    /// other changes, else it opens in a tab of its own.
    pub fn edit_proposal(&mut self, path: &Path, text: &str) {
        let saved = std::fs::read_to_string(path).unwrap_or_default();
        let name = file_name(path);
        self.push_history();
        let i = match self.find_doc(path) {
            Some(i) if !self.docs[i].dirty() || self.docs[i].text() == text => {
                self.docs[i].set_saved(saved);
                self.docs[i].set_text(text);
                i
            }
            Some(_) => {
                // Its tab has changes of its own: the proposal beside it
                // (Save asks where, offering the file).
                let i = self.push_doc(None, String::new(), text.to_string(), format!("{name} (AI proposal)"));
                self.docs[i].suggest = Some(path.to_path_buf());
                i
            }
            None => self.push_doc(Some(path.to_path_buf()), saved, text.to_string(), String::new()),
        };
        self.activate(i);
        let d = &mut self.docs[i];
        d.result = None;
        d.status = format!("{name}: the AI's proposal, not saved");
        self.show();
    }

    /// Generated source (graphics studio and music exports): appended to
    /// the assembler text in front, else in a new tab. Never refused.
    pub fn insert_text(&mut self, text: &str) {
        let into_front = self.doc().is_some_and(|d| d.lang() == Lang::Asm);
        if !into_front {
            let label = self.untitled_name();
            self.push_doc(None, String::new(), String::new(), label);
        }
        let Some(d) = self.doc_mut() else { return };
        let cur = d.text();
        let mut add = String::new();
        if !cur.is_empty() && !cur.ends_with("\n\n") {
            add.push_str(if cur.ends_with('\n') { "\n" } else { "\n\n" });
        }
        add.push_str(text);
        let ends = if add.is_empty() { cur.ends_with('\n') } else { add.ends_with('\n') };
        if !ends {
            add.push('\n');
        }
        d.append(&add);
        let lines = d.text().lines().count();
        d.jump_to = Some(lines.saturating_sub(text.lines().count()) + 1);
        d.status = format!("Inserted {} lines at the end", text.lines().count());
        self.show();
    }

    /// New: an untitled tab (nothing is thrown away).
    pub fn new_tab(&mut self) {
        let label = self.untitled_name();
        self.push_history();
        self.push_doc(None, String::new(), String::new(), label);
        self.focus_code = true;
        self.show();
    }

    /// A tab with the example program.
    fn new_example(&mut self) {
        self.push_history();
        self.push_doc(None, String::new(), EXAMPLE.to_string(), "Example".into());
    }

    /// Ctrl+S: save the text in front to its file (a new text needs Save…).
    pub fn save_shortcut(&mut self) {
        if let Some(d) = self.doc_mut() {
            match d.path.clone() {
                Some(p) => {
                    d.save_to(p);
                }
                None => d.status = "Not saved: use Save to choose a file for it.".into(),
            }
        }
    }

    /// Save every changed tab that has a file; how many were saved. (An
    /// untitled text needs Save to choose a file.)
    pub fn save_all(&mut self) -> usize {
        let mut n = 0;
        let mut untitled = 0;
        for d in &mut self.docs {
            if d.dirty() {
                match d.path.clone() {
                    Some(p) => n += d.save_to(p) as usize,
                    None => untitled += 1,
                }
            }
        }
        if let Some(d) = self.doc_mut() {
            d.status = match (n, untitled) {
                (n, 0) => format!("Saved {n} file{}", if n == 1 { "" } else { "s" }),
                (n, u) => format!("Saved {n}; {u} untitled tab{} need Save to choose a file", if u == 1 { "" } else { "s" }),
            };
        }
        n
    }

    /// Any tab has unsaved changes.
    pub fn any_dirty(&self) -> bool {
        self.docs.iter().any(Doc::dirty)
    }

    /// The tab's title: "Editor", ● while a tab has unsaved changes.
    pub fn title(&self) -> String {
        if self.any_dirty() { "Editor ●".into() } else { "Editor".into() }
    }

    /// A project action changed this file on disk. Keep its open source tab in sync.
    pub(super) fn refresh_clean_file(&mut self, path: &Path) {
        if let Some(i) = self.find_doc(path)
            && !self.docs[i].dirty()
            && let Ok(text) = std::fs::read_to_string(path)
            && self.docs[i].text() != text
        {
            self.docs[i].set_text(&text);
            self.docs[i].set_saved(text);
        }
    }

    /// Open files: path -> unsaved changes (for the Files tree).
    pub fn file_marks(&self) -> std::collections::HashMap<PathBuf, bool> {
        let mut m = std::collections::HashMap::new();
        for d in &self.docs {
            if let Some(p) = &d.path {
                let dirty = d.dirty();
                for k in [Some(p.clone()), std::fs::canonicalize(p).ok()].into_iter().flatten() {
                    let e = m.entry(k).or_insert(false);
                    *e |= dirty;
                }
            }
        }
        m
    }

    /// The tabs with unsaved changes to files under `dir` (before a
    /// build).
    pub fn dirty_under(&self, dir: Option<&Path>) -> Vec<u64> {
        let Some(dir) = dir else { return Vec::new() };
        self.docs
            .iter()
            .filter(|d| d.dirty() && d.path.as_deref().is_some_and(|p| under_project(p, dir)))
            .map(|d| d.id)
            .collect()
    }

    pub(super) fn paths_for(&self, ids: &[u64]) -> Vec<PathBuf> {
        self.docs.iter().filter(|d| ids.contains(&d.id)).filter_map(|d| d.path.clone()).collect()
    }

    /// The caller has resolved all changes to files belonging to this project.
    pub(super) fn project_closed(&mut self, dir: &Path) {
        for i in (0..self.docs.len()).rev() {
            if self.docs[i].path.as_deref().is_some_and(|p| under_project(p, dir)) {
                self.remove_doc(i);
            }
        }
        self.project_dir = None;
        self.want_build = None;
        self.want_reveal = None;
        self.want_move = None;
        self.build_unchecked = false;
        self.build_prompt = None;
        self.files_cache = None;
        self.quick = None;
        self.fif = FindInFiles::default();
    }

    /// Save these tabs (to their files).
    pub fn save_ids(&mut self, ids: &[u64]) -> Result<(), String> {
        let mut result = Ok(());
        for d in self.docs.iter_mut().filter(|d| ids.contains(&d.id)) {
            if let Some(p) = d.path.clone() && !d.save_to(p) && result.is_ok() {
                result = Err(d.status.clone());
            }
        }
        result
    }

    /// A build was asked for with these tabs changed: ask first.
    pub fn ask_before_build(&mut self, run: bool, ids: Vec<u64>) {
        self.build_prompt = Some((run, ids));
    }

    pub fn answer_build(&mut self, a: BuildAnswer) {
        let Some((run, ids)) = self.build_prompt.take() else { return };
        match a {
            BuildAnswer::Save => {
                let _ = self.save_ids(&ids);
                self.want_build = Some(run);
                self.build_unchecked = true;
            }
            BuildAnswer::BuildAnyway => {
                self.want_build = Some(run);
                self.build_unchecked = true;
            }
            BuildAnswer::Cancel => {}
        }
    }

    /// A question is up (it has the keyboard).
    pub fn modal_open(&self) -> bool {
        self.asking.is_some() || self.build_prompt.is_some() || self.lang_ui.rename.is_some()
    }

    /// Close a tab (asking first when it has changes).
    pub fn close(&mut self, i: usize) {
        if let Some(d) = self.docs.get(i) {
            self.close_queue.push(d.id);
        }
        self.process_close_queue();
    }

    /// Ctrl+W: close the tab in front.
    pub fn close_active(&mut self) {
        if !self.docs.is_empty() {
            self.close(self.active);
        }
    }

    /// Every tab but this one.
    pub fn close_others(&mut self, keep: usize) {
        let ids: Vec<u64> = self.docs.iter().enumerate().filter(|(i, _)| *i != keep).map(|(_, d)| d.id).collect();
        self.close_queue.extend(ids);
        self.process_close_queue();
    }

    /// Every tab without unsaved changes.
    pub fn close_saved(&mut self) {
        let ids: Vec<u64> = self.docs.iter().filter(|d| !d.dirty()).map(|d| d.id).collect();
        self.close_queue.extend(ids);
        self.process_close_queue();
    }

    fn process_close_queue(&mut self) {
        while self.asking.is_none() && !self.close_queue.is_empty() {
            let id = self.close_queue.remove(0);
            let Some(i) = self.index_of(id) else { continue };
            if self.docs[i].dirty() {
                self.activate(i);
                self.asking = Some(id);
            } else {
                self.remove_doc(i);
            }
        }
    }

    pub fn answer_close(&mut self, a: CloseAnswer) {
        let Some(id) = self.asking.take() else { return };
        let Some(i) = self.index_of(id) else { return };
        match a {
            CloseAnswer::Save => {
                if self.docs[i].save_or_ask() {
                    self.remove_doc(i);
                } else {
                    self.close_queue.clear();
                }
            }
            CloseAnswer::Discard => self.remove_doc(i),
            CloseAnswer::Cancel => self.close_queue.clear(),
        }
        self.process_close_queue();
    }

    fn remove_doc(&mut self, i: usize) {
        let d = self.docs.remove(i);
        self.lang.close(d.id);
        if let Some(p) = &d.path {
            self.note_recent(p);
        }
        self.mru.retain(|x| *x != d.id);
        self.walk = None;
        if self.docs.is_empty() {
            self.active = 0;
            return;
        }
        // The most recently used tab comes to the front.
        let next = self.mru.first().and_then(|id| self.index_of(*id)).unwrap_or(i.min(self.docs.len() - 1));
        self.activate(next);
    }

    /// The project's text files (rescanned every couple of seconds).
    fn project_files(&mut self) -> Vec<PathBuf> {
        let Some(root) = self.project_dir.clone() else { return Vec::new() };
        let fresh = self.files_cache.as_ref().is_some_and(|(r, t, _)| *r == root && t.elapsed() < Duration::from_secs(2));
        if !fresh {
            self.files_cache = Some((root.clone(), Instant::now(), nav::project_files(&root)));
        }
        self.files_cache.as_ref().map(|c| c.2.clone()).unwrap_or_default()
    }

    /// The file is part of the open game project.
    fn in_project(&self, p: &Path) -> bool {
        self.project_dir.as_deref().is_some_and(|d| under_project(p, d))
    }

    /// Run find in files for the field's text.
    fn search(&mut self) {
        let files = self.project_files();
        let open: Vec<(PathBuf, String)> =
            self.docs.iter().filter_map(|d| d.path.clone().map(|p| (p, d.text().to_string()))).collect();
        let lookup = |p: &Path| open.iter().find(|(q, _)| q == p).map(|(_, t)| t.clone());
        self.fif.searched = self.fif.query.clone();
        self.fif.searched_opts = self.fif.opts;
        let m = match Matcher::new(&self.fif.query, self.fif.opts) {
            Ok(m) => {
                self.fif.error = None;
                m
            }
            Err(e) => {
                self.fif.error = Some(e);
                self.fif.hits.clear();
                self.fif.preview.clear();
                return;
            }
        };
        let (hits, more) = nav::find_in_files_with(&files, &lookup, &m, MAX_HITS);
        self.fif.hits = hits;
        self.fif.more = more;
        if let Some(with) = self.fif.replace.clone() {
            let (p, more) = nav::replace_preview(&files, &lookup, &m, &with, MAX_HITS);
            self.fif.preview = p;
            self.fif.preview_more = more;
            self.fif.preview_for = Some((self.fif.query.clone(), self.fif.opts, with));
        }
    }

    /// Replace in files: the changes that are on, made in the files' tabs
    /// (opened when need be; unsaved, Save writes them). One undo step a
    /// tab; `undo_replace` takes them all back.
    pub fn replace_in_files(&mut self) -> (usize, usize) {
        let front = self.doc().map(|d| d.id);
        let preview = std::mem::take(&mut self.fif.preview);
        let mut undo = Vec::new();
        let (mut n, mut files) = (0, 0);
        for f in preview.iter().filter(|f| f.on() > 0) {
            let i = match self.find_doc(&f.path) {
                Some(i) => i,
                None => match std::fs::read_to_string(&f.path) {
                    Ok(t) => self.push_doc(Some(f.path.clone()), t.clone(), t, String::new()),
                    Err(_) => continue,
                },
            };
            let d = &mut self.docs[i];
            let text = d.text().to_string();
            let changes: Vec<(Pos, Pos, String)> = f
                .changes
                .iter()
                .filter(|c| c.on && text.get(c.start..c.end) == Some(c.old.as_str()))
                .map(|c| (d.code.buf.pos_at(c.start), d.code.buf.pos_at(c.end), c.new.clone()))
                .collect();
            if changes.is_empty() {
                continue;
            }
            let keep = d.code.cursors.clone();
            d.code.change(&changes, code::Kind::Other, clock(), Some(keep));
            d.code.history.seal();
            d.find.cache = None;
            n += changes.len();
            files += 1;
            undo.push((d.id, d.code.buf.version()));
        }
        if let Some(i) = front.and_then(|id| self.index_of(id)) {
            self.activate(i);
        }
        self.fif.undo = undo;
        self.fif.status = match n {
            0 => "Nothing replaced (the files changed since: search again)".into(),
            n => format!(
                "Replaced {n} in {files} file{}: unsaved in their tabs (Save all writes them)",
                if files == 1 { "" } else { "s" }
            ),
        };
        self.fif.preview_for = None;
        self.search();
        (n, files)
    }

    /// Take back the last replace in files (in every tab it changed that
    /// has not changed since).
    pub fn undo_replace(&mut self) -> usize {
        let mut n = 0;
        for (id, v) in std::mem::take(&mut self.fif.undo) {
            if let Some(i) = self.index_of(id)
                && self.docs[i].code.buf.version() == v
                && self.docs[i].code.undo()
            {
                self.docs[i].find.cache = None;
                n += 1;
            }
        }
        self.fif.status = format!("Undone in {n} tab{}", if n == 1 { "" } else { "s" });
        self.fif.preview_for = None;
        self.search();
        n
    }

    /// Open a find-in-files result with its match selected.
    fn open_hit(&mut self, h: &nav::Hit) -> Result<(), String> {
        self.open_at(&h.path, h.line)?;
        if let Some(d) = self.doc_mut() {
            let start = d.line_start(h.line);
            let line = d.text()[start..].lines().next().unwrap_or("");
            let lead = line.len() - line.trim_start().len();
            d.jump_to = None;
            d.show_range(start + lead + h.start, start + lead + h.end);
        }
        Ok(())
    }

    /// The questions: "Save the changes?" when a tab closes, "Save before
    /// building?". Drawn over everything (they have the keyboard).
    pub fn modals(&mut self, ctx: &egui::Context, save_before_build: &mut bool) {
        self.process_close_queue();
        // F2's rename dialog (U7.3b).
        self.rename_ui(ctx);
        self.fixes_ui(ctx);
        if let Some(id) = self.asking {
            let Some(i) = self.index_of(id) else {
                self.asking = None;
                return;
            };
            let name = self.docs[i].name();
            let mut answer = None;
            egui::Modal::new(egui::Id::unique("ferrite-editor-close")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(RichText::new(format!("Save the changes to {name}?")).heading().strong());
                ui.add_space(4.0);
                ui.add(egui::Label::new("The tab is closing. Your changes are lost if you don't save them.").wrap());
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(RichText::new("Save").strong()).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        answer = Some(CloseAnswer::Save);
                    }
                    if ui.button("Don't save").clicked() {
                        answer = Some(CloseAnswer::Discard);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        answer = Some(CloseAnswer::Cancel);
                    }
                });
            });
            if let Some(a) = answer {
                self.answer_close(a);
            }
            return;
        }
        if let Some((_, ids)) = &self.build_prompt {
            let names: Vec<String> = ids.iter().filter_map(|id| self.index_of(*id)).map(|i| self.docs[i].name()).collect();
            let mut answer = None;
            egui::Modal::new(egui::Id::unique("ferrite-editor-build")).show(ctx, |ui| {
                ui.set_max_width(440.0);
                ui.label(RichText::new("Save before building?").heading().strong());
                ui.add_space(4.0);
                ui.add(egui::Label::new("The build reads the files on disk. These have unsaved changes in the Editor:").wrap());
                for n in &names {
                    ui.label(RichText::new(format!("•  {n}")).strong());
                }
                ui.add_space(4.0);
                ui.checkbox(save_before_build, "Always save before building")
                    .on_hover_text("Also in Settings > Studio");
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(RichText::new("Save and build").strong()).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        answer = Some(BuildAnswer::Save);
                    }
                    if ui.button("Build without saving").clicked() {
                        answer = Some(BuildAnswer::BuildAnyway);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        answer = Some(BuildAnswer::Cancel);
                    }
                });
            });
            if let Some(a) = answer {
                self.answer_build(a);
            }
        }
    }

    /// The tab strip: ⌄ (every tab), then a tab per document (● changed,
    /// ✖ closes, middle click closes, right click: more). Wraps onto more
    /// rows in a narrow pane.
    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let mut pick = None;
        let mut close = None;
        let mut close_others = None;
        let mut close_saved = false;
        let mut reveal = None;
        let names = self.tab_names();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.menu_button("⌄", |ui| {
                for (i, d) in self.docs.iter().enumerate() {
                    let text = format!("{}{}", names[i], if d.dirty() { " ●" } else { "" });
                    let r = ui.selectable_label(i == self.active, text);
                    let r = match &d.path {
                        Some(p) => r.on_hover_text(p.display().to_string()),
                        None => r,
                    };
                    if r.clicked() {
                        pick = Some(i);
                        ui.close();
                    }
                }
                if self.docs.is_empty() {
                    ui.label(RichText::new("No tabs are open").weak());
                }
                ui.separator();
                if ui.button("New from the example").clicked() {
                    self.new_example();
                    ui.close();
                }
                // U7.2: the views.
                ui.separator();
                let split = if self.split.is_some() { "One view" } else { "Split the editor" };
                if ui.button(keys::with_key(split, Command::SplitEditor)).on_hover_text("The same tab twice, or drag another tab onto a side").clicked() {
                    self.toggle_split();
                    ui.close();
                }
                // U7.4: word wrap; more views and their layout.
                let wrap_on = self.doc().is_some_and(|d| d.wrap);
                if ui
                    .add(egui::Button::selectable(wrap_on, keys::with_key("Word wrap (this tab)", Command::WordWrap)))
                    .on_hover_text("Long lines go on over several rows (no scrolling sideways); kept for the tab")
                    .clicked()
                {
                    self.toggle_wrap();
                    ui.close();
                }
                let n = self.split.as_ref().map_or(1, |s| s.panes.len());
                if ui
                    .add_enabled(n < MAX_VIEWS, egui::Button::new(format!("Add a view ({n} of {MAX_VIEWS})")))
                    .on_hover_text("Another view of the tab in front (four: a 2x2 grid; Ctrl+1..4 moves the keys between them)")
                    .clicked()
                {
                    self.add_view();
                    ui.close();
                }
                if let Some(s) = &self.split {
                    let cur = s.layout;
                    ui.horizontal(|ui| {
                        ui.label("Views:");
                        for (l, name, tip) in [(SplitLayout::Row, "↔", "Side by side"), (SplitLayout::Column, "↕", "Top and bottom"), (SplitLayout::Grid, "⊞", "A grid (three or four views)")] {
                            if ui.selectable_label(cur == l, name).on_hover_text(tip).clicked() {
                                self.set_split_layout(l);
                            }
                        }
                    });
                }
                ui.checkbox(&mut self.minimap, "Minimap").on_hover_text("A small map of the text on the right (not in a pane narrower than 500 px)");
            })
            .response
            .on_hover_text("Every open tab");
            // U1.3: swap the screen and the Editor.
            if let Some(tip) = &self.swap_button
                && ui.button(super::swap::ICON).on_hover_text(tip.as_str()).clicked()
            {
                self.want_swap = true;
            }
            let mut rects = Vec::with_capacity(self.docs.len());
            let mut drag = self.tab_drag;
            let mut dropped = None;
            for (i, d) in self.docs.iter().enumerate() {
                let (r, x) = tab_widget(ui, &names[i], d.dirty(), i == self.active);
                rects.push(r.rect);
                // Drag to reorder (the order is kept with the session).
                if r.drag_started() {
                    drag = Some((i, i));
                }
                if r.drag_stopped()
                    && let Some((from, to)) = drag.take()
                {
                    dropped = Some((from, to));
                }
                let r = match &d.path {
                    Some(p) => r.on_hover_text(p.display().to_string()),
                    None => r.on_hover_text("Not saved to a file yet"),
                };
                if x || r.middle_clicked() {
                    close = Some(i);
                } else if r.clicked() {
                    pick = Some(i);
                }
                r.context_menu(|ui| {
                    if ui.button(keys::with_key("Close", Command::CloseTab)).clicked() {
                        close = Some(i);
                        ui.close();
                    }
                    if ui.button("Close others").clicked() {
                        close_others = Some(i);
                        ui.close();
                    }
                    if ui.button("Close saved").on_hover_text("Every tab without unsaved changes").clicked() {
                        close_saved = true;
                        ui.close();
                    }
                    ui.separator();
                    let path = d.path.clone();
                    if ui.add_enabled(path.is_some(), egui::Button::new("Copy path")).clicked() {
                        if let Some(p) = &path {
                            ui.ctx().copy_text(p.display().to_string());
                        }
                        ui.close();
                    }
                    let in_project = path.as_deref().is_some_and(|p| self.in_project(p));
                    if ui
                        .add_enabled(in_project, egui::Button::new("Reveal in project"))
                        .on_disabled_hover_text("Not a file of the open game project")
                        .clicked()
                    {
                        reveal = path.clone();
                        ui.close();
                    }
                });
            }
            if let Some((from, to)) = &mut drag
                && let Some(p) = ui.ctx().pointer_interact_pos()
            {
                if let Some(j) = rects.iter().position(|r| r.contains(p)) {
                    *to = j;
                }
                // Where it goes: a bar before (or after) that tab.
                if let Some(r) = rects.get(*to)
                    && *to != *from
                {
                    let x = if *to > *from { r.right() + 1.0 } else { r.left() - 1.0 };
                    ui.painter().line_segment([egui::pos2(x, r.top()), egui::pos2(x, r.bottom())], egui::Stroke::new(2.0, theme::ACCENT_TEXT));
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            self.tab_drag = drag;
            if let Some((from, to)) = dropped {
                self.tab_drag = None;
                // U7.2: onto a view, to that side; else to its new place.
                match ui.ctx().input(|i| i.pointer.latest_pos()).filter(|p| self.editor_rect.contains(*p)) {
                    Some(p) => self.drop_tab(from, p),
                    None => self.move_tab(from, to),
                }
            }
        });
        if let Some(i) = pick {
            if i != self.active {
                self.push_history();
                self.activate(i);
            }
            self.focus_code = true;
        }
        if let Some(i) = close {
            self.close(i);
        }
        if let Some(i) = close_others {
            self.close_others(i);
        }
        if close_saved {
            self.close_saved();
        }
        if reveal.is_some() {
            self.want_reveal = reveal;
        }
    }

    /// Move a tab to another place in the strip (the one in front stays in
    /// front).
    pub fn move_tab(&mut self, from: usize, to: usize) {
        let n = self.docs.len();
        if from == to || from >= n || to >= n {
            return;
        }
        let front = self.docs[self.active].id;
        let d = self.docs.remove(from);
        self.docs.insert(to, d);
        self.active = self.index_of(front).unwrap_or(0);
    }

    /// The unsaved texts as they are now (a stamp of their versions).
    fn change_stamp(&self) -> u64 {
        self.docs
            .iter()
            .filter(|d| d.dirty())
            .fold(1, |h, d| h.wrapping_mul(1_000_003).wrapping_add(d.id.wrapping_mul(7919) ^ d.code.buf.version()))
    }

    /// Time to autosave (`now` from [`clock`]): the unsaved text changed
    /// and the last autosave (or the change) is `AUTOSAVE_SECS` old. The
    /// app then writes the session (autosave files, never the user's
    /// files).
    pub fn autosave_due(&mut self, now: f64) -> bool {
        let stamp = self.change_stamp();
        if stamp == self.autosave_stamp {
            self.autosave_clock = now;
            return false;
        }
        if now - self.autosave_clock >= AUTOSAVE_SECS {
            self.autosave_stamp = stamp;
            self.autosave_clock = now;
            return true;
        }
        false
    }

    /// The tabs' names: the file's name, with its folder when two tabs
    /// have the same name.
    fn tab_names(&self) -> Vec<String> {
        let names: Vec<String> = self.docs.iter().map(Doc::name).collect();
        self.docs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let twice = names.iter().filter(|n| **n == names[i]).count() > 1;
                match (&d.path, twice) {
                    (Some(p), true) => {
                        let parent = p.parent().and_then(|x| x.file_name()).map(|x| x.to_string_lossy().into_owned());
                        format!("{} — {}", names[i], parent.unwrap_or_default())
                    }
                    _ => names[i].clone(),
                }
            })
            .collect()
    }

    /// A list chosen from with the keyboard: ⏶⏷ move, Enter picks, Esc
    /// closes. The rows: (text, hover). Returns (picked row, closed).
    fn picker_ui(
        ui: &mut egui::Ui,
        p: &mut Picker,
        id: &str,
        hint: &str,
        rows: &[(String, String)],
        more: usize,
    ) -> (Option<usize>, bool) {
        let shown = rows.len();
        let (up, down, enter, esc) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if up {
            p.selected = p.selected.saturating_sub(1);
        }
        if down && shown > 0 {
            p.selected = (p.selected + 1).min(shown - 1);
        }
        p.selected = p.selected.min(shown.saturating_sub(1));
        let mut picked = None;
        let mut closed = esc;
        egui::Frame::group(ui.style()).fill(theme::BG_FIELD).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 44.0).max(60.0);
                let r = ui.add(egui::TextEdit::singleline(&mut p.query).id(egui::Id::unique(id)).desired_width(w).hint_text(hint));
                if std::mem::take(&mut p.focus) {
                    r.request_focus();
                }
                if r.changed() {
                    p.selected = 0;
                }
                if ui.small_button("✖").on_hover_text("Close (Esc)").clicked() {
                    closed = true;
                }
            });
            if rows.is_empty() {
                ui.label(RichText::new("Nothing matches.").weak());
            }
            for (i, (text, hover)) in rows.iter().enumerate() {
                let b = egui::Button::selectable(i == p.selected, text.as_str()).truncate().min_size(egui::vec2(ui.available_width(), 0.0));
                let r = ui.add(b);
                let r = if hover.is_empty() { r } else { r.on_hover_text(hover) };
                if r.clicked() {
                    picked = Some(i);
                }
                if i == p.selected && (up || down) {
                    r.scroll_to_me(None);
                }
            }
            if more > 0 {
                ui.label(RichText::new(format!("{more} more: type more of the name")).small().weak());
            }
            ui.add(egui::Label::new(RichText::new("⏶⏷ choose · Enter opens · Esc closes").small().weak()).truncate());
        });
        if enter && shown > 0 {
            picked = Some(p.selected);
        }
        (picked, closed || picked.is_some())
    }

    /// Ctrl+P: the project's files, then recent files, by fuzzy match.
    fn quick_ui(&mut self, ui: &mut egui::Ui) {
        let Some(mut p) = self.quick.take() else { return };
        let files = self.project_files();
        let cands = nav::candidates(self.project_dir.as_deref(), &files, &self.recent);
        let found = nav::quick_matches(&cands, &p.query);
        const SHOWN: usize = 12;
        let rows: Vec<(String, String)> = found
            .iter()
            .take(SHOWN)
            .map(|&i| {
                let c = &cands[i];
                let open = if self.find_doc(&c.path).is_some() { "  (open)" } else { "" };
                let tag = if c.recent { "  (recent)" } else { "" };
                (format!("{}{open}{tag}", c.shown), c.path.display().to_string())
            })
            .collect();
        let more = found.len().saturating_sub(SHOWN);
        let hint = if self.project_dir.is_some() { "Go to a file of the project (or a recent one)" } else { "Go to a recent file (open a project for its files)" };
        let (picked, closed) = Self::picker_ui(ui, &mut p, "editor-quick-open", hint, &rows, more);
        if let Some(i) = picked {
            let path = cands[found[i]].path.clone();
            if let Err(e) = self.open_at(&path, 1) {
                if let Some(d) = self.doc_mut() {
                    d.status = e;
                }
            } else if let Some(d) = self.doc_mut() {
                // Keep the cursor where it was in a tab already open.
                if d.cursor > 0 {
                    d.jump_to = None;
                    let c = d.cursor;
                    d.show_range(c, c);
                }
            }
        }
        if !closed {
            self.quick = Some(p);
        }
    }

    /// Ctrl+Shift+O: the symbols of the text in front.
    fn symbol_ui(&mut self, ui: &mut egui::Ui) {
        let Some(mut p) = self.symbol_pick.take() else { return };
        let Some(d) = self.doc() else { return };
        let syms = self.service_symbols(d.id, d.code.buf.version()).unwrap_or_else(|| nav::symbols(d.text(), d.lang()));
        let mut found: Vec<(i32, usize)> = syms
            .iter()
            .enumerate()
            .filter_map(|(i, s)| super::palette::score(&p.query, &s.name).map(|sc| (sc, i)))
            .collect();
        if !p.query.trim().is_empty() {
            found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        }
        const SHOWN: usize = 14;
        let rows: Vec<(String, String)> = found
            .iter()
            .take(SHOWN)
            .map(|&(_, i)| (format!("{}   {} · line {}", syms[i].name, syms[i].kind, syms[i].line), String::new()))
            .collect();
        let more = found.len().saturating_sub(SHOWN);
        let hint = format!("Go to a symbol in {} ({} found)", d.name(), syms.len());
        let (picked, closed) = Self::picker_ui(ui, &mut p, "editor-symbols", &hint, &rows, more);
        if let Some(k) = picked {
            let line = syms[found[k].1].line;
            self.push_history();
            if let Some(d) = self.doc_mut() {
                d.jump_to = Some(line);
            }
        }
        if !closed {
            self.symbol_pick = Some(p);
        }
    }

    /// Ctrl+Tab held: where Ctrl's release goes.
    fn walk_ui(&mut self, ui: &mut egui::Ui) {
        let Some(k) = self.walk else { return };
        let names = self.tab_names();
        egui::Frame::group(ui.style()).fill(theme::BG_FIELD).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Switch to (let go of Ctrl):").small().weak());
            for (n, id) in self.mru.iter().enumerate().take(10) {
                if let Some(i) = self.index_of(*id) {
                    ui.add(egui::Button::selectable(n == k, names[i].as_str()).truncate());
                }
            }
        });
    }

    /// Ctrl+Shift+F: find in the project's files (the open tabs' unsaved
    /// text included); a result opens at its line. With Replace: a preview
    /// of every change, each file's and each change's own checkbox, made in
    /// the files' tabs (unsaved) and undone together.
    fn fif_ui(&mut self, ui: &mut egui::Ui) {
        use egui::{Key, Modifiers};
        let mut open = None;
        let (mut do_replace, mut do_undo) = (false, false);
        egui::Frame::group(ui.style()).fill(theme::BG_FIELD).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label("Find in files:");
                if self.fif.had_keys && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                    self.fif.open = false;
                    self.fif.had_keys = false;
                    return;
                }
                let wide = ui.available_width() >= 640.0;
                let room = ui.available_size_before_wrap().x;
                let w = if wide { (room - 250.0).clamp(120.0, 420.0) } else { (room - 8.0).max(60.0) };
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.fif.query)
                        .id(egui::Id::unique("editor-find-in-files"))
                        .desired_width(w)
                        .hint_text("text in the project's files"),
                );
                if std::mem::take(&mut self.fif.focus) {
                    r.request_focus();
                }
                self.fif.had_keys = r.has_focus();
                if r.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                    r.request_focus();
                }
                ui.toggle_value(&mut self.fif.opts.case, RichText::new("Aa").monospace()).on_hover_text("Match case");
                ui.toggle_value(&mut self.fif.opts.word, RichText::new("W").monospace()).on_hover_text("Whole words only");
                ui.toggle_value(&mut self.fif.opts.regex, RichText::new(".*").monospace()).on_hover_text("Regular expression");
                let mut rep = self.fif.replace.is_some();
                if ui.toggle_value(&mut rep, "Replace").on_hover_text("Replace in the project's files, with a preview").changed() {
                    self.fif.replace = rep.then(String::new);
                    self.fif.preview_for = None;
                }
                if ui.small_button("✖").on_hover_text("Close (Esc)").clicked() {
                    self.fif.open = false;
                }
            });
            if !self.fif.open {
                return;
            }
            if let Some(mut with) = self.fif.replace.take() {
                let on: usize = self.fif.preview.iter().map(nav::FileChanges::on).sum();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Replace with:");
                    let wide = ui.available_width() >= 640.0;
                    let room = ui.available_size_before_wrap().x;
                    let w = if wide { (room - 250.0).clamp(120.0, 420.0) } else { (room - 8.0).max(60.0) };
                    let r = ui.add(egui::TextEdit::singleline(&mut with).id(egui::Id::unique("editor-replace-in-files")).desired_width(w).hint_text("text"));
                    self.fif.had_keys |= r.has_focus();
                    if ui
                        .add_enabled(on > 0, egui::Button::new(RichText::new(format!("Replace {on}")).strong()))
                        .on_hover_text("Make the changes ticked below in the files' tabs (unsaved: Save all writes them)")
                        .on_disabled_hover_text("Nothing ticked to replace")
                        .clicked()
                    {
                        do_replace = true;
                    }
                    if ui
                        .add_enabled(!self.fif.undo.is_empty(), egui::Button::new("↩ Undo"))
                        .on_hover_text("Take back the last replace in every tab it changed")
                        .clicked()
                    {
                        do_undo = true;
                    }
                });
                self.fif.replace = Some(with);
            }
            let stale = self.fif.query != self.fif.searched
                || self.fif.opts != self.fif.searched_opts
                || self.fif.replace.as_ref().is_some_and(|w| self.fif.preview_for.as_ref() != Some(&(self.fif.query.clone(), self.fif.opts, w.clone())));
            if stale {
                self.search();
            }
            if !self.fif.status.is_empty() {
                ui.add(egui::Label::new(RichText::new(&self.fif.status).color(theme::TEXT_WEAK)).wrap());
            }
            if self.project_dir.is_none() {
                ui.label(RichText::new("No game project is open: open one to search its files.").weak());
                return;
            }
            if self.fif.query.is_empty() {
                ui.label(RichText::new("Type to search every text file of the project.").weak());
                return;
            }
            if let Some(e) = &self.fif.error {
                ui.add(egui::Label::new(RichText::new(format!("✖ Not a valid pattern: {e}")).color(theme::ERROR)).wrap());
                return;
            }
            let root = self.project_dir.clone();
            let rel = |p: &Path| root.as_deref().and_then(|r| p.strip_prefix(r).ok()).unwrap_or(p).display().to_string();
            if self.fif.replace.is_some() {
                let n: usize = self.fif.preview.iter().map(|f| f.changes.len()).sum();
                let on: usize = self.fif.preview.iter().map(nav::FileChanges::on).sum();
                let summary = match n {
                    0 => "Nothing to replace in the project's files".to_string(),
                    _ => format!(
                        "{on} of {n}{} change{} in {} file{} ticked",
                        if self.fif.preview_more { "+" } else { "" },
                        if n == 1 { "" } else { "s" },
                        self.fif.preview.len(),
                        if self.fif.preview.len() == 1 { "" } else { "s" }
                    ),
                };
                ui.label(RichText::new(summary).weak());
                // One row a file or a change (only the rows on screen are drawn).
                let rows: Vec<(usize, Option<usize>)> = self
                    .fif
                    .preview
                    .iter()
                    .enumerate()
                    .flat_map(|(f, fc)| std::iter::once((f, None)).chain((0..fc.changes.len()).map(move |c| (f, Some(c)))))
                    .collect();
                let row_h = ui.spacing().interact_size.y;
                let preview = &mut self.fif.preview;
                egui::ScrollArea::vertical().id_salt("editor-replace-preview").max_height(260.0).auto_shrink([false, true]).show_rows(
                    ui,
                    row_h,
                    rows.len(),
                    |ui, range| {
                        for &(f, c) in &rows[range] {
                            ui.horizontal(|ui| match c {
                                None => {
                                    let fc = &mut preview[f];
                                    let (on, all) = (fc.on(), fc.changes.len());
                                    let mut tick = on > 0;
                                    let label = format!("{}  ({on} of {all})", rel(&fc.path));
                                    if ui.checkbox(&mut tick, RichText::new(label).strong()).on_hover_text("Every change in this file").changed() {
                                        fc.changes.iter_mut().for_each(|c| c.on = tick);
                                    }
                                }
                                Some(c) => {
                                    ui.add_space(theme::SPACE_L);
                                    let path = preview[f].path.clone();
                                    let ch = &mut preview[f].changes[c];
                                    ui.checkbox(&mut ch.on, "").on_hover_text("Make this change");
                                    let r = ui.add(egui::Label::new(change_job(ch)).truncate().sense(egui::Sense::click()));
                                    if r.on_hover_text("Open at this line").clicked() {
                                        let h = nav::Hit {
                                            path,
                                            line: ch.line,
                                            start: 0,
                                            end: 0,
                                            text: String::new(),
                                        };
                                        open = Some((h, Some((ch.start, ch.end))));
                                    }
                                }
                            });
                        }
                    },
                );
                return;
            }
            let files = {
                let mut f: Vec<&Path> = self.fif.hits.iter().map(|h| h.path.as_path()).collect();
                f.dedup();
                f.len()
            };
            let n = self.fif.hits.len();
            let summary = match n {
                0 => "Not found in the project's files".to_string(),
                _ => format!(
                    "{n}{} match{} in {files} file{}",
                    if self.fif.more { "+" } else { "" },
                    if n == 1 { "" } else { "es" },
                    if files == 1 { "" } else { "s" }
                ),
            };
            ui.label(RichText::new(summary).weak());
            egui::ScrollArea::vertical().id_salt("editor-fif-hits").max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                let mut last: Option<&Path> = None;
                let mut last_line = 0;
                for h in &self.fif.hits {
                    // One row a line (the first match on it).
                    if last == Some(h.path.as_path()) && last_line == h.line {
                        continue;
                    }
                    last_line = h.line;
                    if last != Some(h.path.as_path()) {
                        ui.add(egui::Label::new(RichText::new(rel(&h.path)).strong()).truncate());
                        last = Some(h.path.as_path());
                    }
                    let b = egui::Button::new(RichText::new(format!("{:>5}  {}", h.line, h.text)).monospace().size(12.0))
                        .frame(false)
                        .truncate()
                        .min_size(egui::vec2(ui.available_width(), 0.0));
                    if ui.add(b).on_hover_text("Open at this line").clicked() {
                        open = Some((h.clone(), None));
                    }
                }
            });
        });
        if do_replace {
            self.replace_in_files();
        }
        if do_undo {
            self.undo_replace();
        }
        if let Some((h, range)) = open {
            let r = match range {
                None => self.open_hit(&h),
                Some((a, b)) => self.open_at(&h.path, h.line).map(|()| {
                    if let Some(d) = self.doc_mut() {
                        d.jump_to = None;
                        d.show_range(a, b);
                    }
                }),
            };
            if let Err(e) = r
                && let Some(d) = self.doc_mut()
            {
                d.status = e;
            }
        }
    }

    /// The language, the file and the cursor, in one small line.
    fn status_line(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // The language service's problems count (U7.3b), then the rest.
            self.problems_chip(ui);
            self.status_text(ui);
        });
    }

    fn status_text(&mut self, ui: &mut egui::Ui) {
        let open_menu = std::mem::take(&mut self.lang_ui.lang_menu);
        let Some(d) = self.doc() else { return };
        let (line, col) = d.line_col();
        if d.path.is_none() {
            // U7.3c: an untitled text's language, detected or chosen; a
            // click chooses.
            let (lang, choice) = (d.lang(), d.lang_choice);
            let text = format!("{} {}", lang.name(), if choice.is_some() { "⏷" } else { "(detected) ⏷" });
            let r = ui
                .add(egui::Label::new(RichText::new(text).small().color(theme::TEXT_BODY)).sense(egui::Sense::click()))
                .on_hover_text("The language of this untitled text: colours, checks, folding, the toolbar and Ctrl+Shift+O follow it. Click: choose it");
            let cmd = if r.clicked() {
                Some(egui::SetOpenCommand::Toggle)
            } else if open_menu {
                Some(egui::SetOpenCommand::Bool(true))
            } else {
                None
            };
            let mut pick: Option<Option<Lang>> = None;
            egui::Popup::menu(&r).open_memory(cmd).show(|ui| {
                for l in Lang::ALL {
                    if ui.selectable_label(choice == Some(l), l.name()).clicked() {
                        pick = Some(Some(l));
                    }
                }
                ui.separator();
                if ui.selectable_label(choice.is_none(), "Detect from the text").clicked() {
                    pick = Some(None);
                }
            });
            let text = format!("· not saved to a file yet · Ln {line}, Col {col}");
            ui.add(egui::Label::new(RichText::new(text).small().color(theme::TEXT_WEAK)).truncate());
            if let Some(p) = pick {
                let d = &mut self.docs[self.active];
                d.set_lang_choice(p);
                d.status = format!("Language: {}", d.lang().name());
            }
            return;
        }
        let path = match &d.path {
            Some(p) => match self.project_dir.as_deref().and_then(|r| p.strip_prefix(r).ok()) {
                Some(rel) => rel.display().to_string(),
                None => p.display().to_string(),
            },
            None => "not saved to a file yet".to_string(),
        };
        let text = format!("{} · {path} · Ln {line}, Col {col}", d.lang().name());
        ui.add(egui::Label::new(RichText::new(text).small().color(theme::TEXT_WEAK)).truncate());
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, symbols: &mut Symbols, paused: bool) {
        if self.walk.is_some() && !ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
            self.commit_walk();
        }
        self.lang_frame(ui.ctx());
        self.move_menu();
        self.tab_strip(ui);
        self.walk_ui(ui);
        self.quick_ui(ui);
        self.symbol_ui(ui);
        if self.fif.open {
            self.fif_ui(ui);
        }
        self.refs_ui(ui);
        if self.docs.is_empty() {
            ui.add_space(theme::SPACE_L);
            ui.label(RichText::new("No files are open.").weak());
            ui.horizontal_wrapped(|ui| {
                if ui.button("✚ New").clicked() {
                    self.new_tab();
                }
                if ui.button("📂 Open…").clicked() {
                    self.open_dialog(actions);
                }
                if ui.button(keys::with_key("🔎 Go to file", Command::QuickOpen)).clicked() {
                    self.quick_open();
                }
            });
            return;
        }
        self.toolbar(ui, actions, symbols, paused);
        self.status_line(ui);
        let d = &mut self.docs[self.active];
        if !d.status.is_empty() {
            let color = match d.result {
                Some(Ok(_)) => Color32::from_rgb(140, 220, 140),
                Some(Err(_)) => Color32::from_rgb(255, 170, 120),
                None => theme::TEXT_WEAK,
            };
            ui.add(egui::Label::new(RichText::new(&d.status).color(color)).wrap());
        }
        if let Some(Err(errors)) = &d.result {
            let mut go = None;
            egui::ScrollArea::vertical().id_salt(("asmerr", d.id)).max_height(90.0).show(ui, |ui| {
                for e in errors {
                    let r = ui.add(
                        egui::Label::new(
                            RichText::new(format!("{}:{}: {}", e.line, e.column, e.message))
                                .monospace()
                                .color(Color32::from_rgb(255, 130, 120)),
                        )
                        .sense(egui::Sense::click()),
                    );
                    if r.on_hover_text("Click: go to the line").clicked() {
                        go = Some(e.line);
                    }
                }
            });
            if go.is_some() {
                d.jump_to = go;
            }
        }
        if self.show_listing
            && let Some(Ok(a)) = &d.result
        {
            egui::ScrollArea::vertical().id_salt(("asmlist", d.id)).max_height(180.0).show(ui, |ui| {
                for l in &a.listing {
                    let bytes: String = l.bytes.iter().take(6).map(|b| format!("{b:02X} ")).collect();
                    let more = if l.bytes.len() > 6 { "…" } else { " " };
                    ui.label(
                        RichText::new(format!("{:>4} {:04X}  {bytes:<18}{more} {}", l.line, l.address, l.source))
                            .monospace()
                            .size(11.5),
                    );
                }
            });
            ui.separator();
        }
        find_ui(d, ui);
        self.editor(ui, actions);
    }

    fn open_dialog(&mut self, actions: &mut Vec<Action>) {
        let mut d = rfd::FileDialog::new()
            .add_filter("Sources", &["asm", "z80", "s", "a80", "inc", "c", "h", "bas", "bi"])
            .add_filter("All files", &["*"]);
        if let Some(dir) = &self.project_dir {
            d = d.set_directory(dir);
        }
        if let Some(p) = d.pick_file() {
            match self.open_at(&p, 1) {
                Ok(()) => actions.push(Action::AsmFileChanged),
                Err(e) => {
                    if let Some(d) = self.doc_mut() {
                        d.status = e;
                    }
                }
            }
        }
    }

    /// The buttons for the language in front: files, then assemble and
    /// run (asm, and BASIC outside a project), the project's Build and
    /// Build & Run (its files).
    fn toolbar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, symbols: &mut Symbols, paused: bool) {
        let lang = self.docs[self.active].lang();
        let in_project = self.docs[self.active].path.as_deref().is_some_and(|p| self.in_project(p));
        let dirty = self.any_dirty();
        // A narrow pane: the file buttons in a menu (fewer rows).
        let compact = ui.available_width() < 420.0;
        ui.horizontal_wrapped(|ui| {
            if compact {
                ui.menu_button("☰ File", |ui| self.file_buttons(ui, actions, dirty)).response.on_hover_text("New, Open, Save, Save as, Save all");
            } else {
                self.file_buttons(ui, actions, dirty);
            }
            ui.separator();
            let d = &mut self.docs[self.active];
            let standalone = lang == Lang::Asm || (lang == Lang::Basic && !in_project);
            if standalone {
                let what = if lang == Lang::Basic { "Compile with zxc" } else { "Check and build" };
                if ui.button("Assemble").on_hover_text(format!("{what}; labels go to the debugger")).clicked() {
                    d.assemble(symbols);
                }
                if ui.button("To memory").on_hover_text("Assemble and write into the machine's memory").clicked()
                    && let Some(a) = d.assemble(symbols)
                {
                    actions.push(Action::SetPaused(true));
                    actions.push(Action::Debug(DebugCmd::Write(a.chunks.clone())));
                    actions.push(Action::SetPaused(paused));
                    d.status.push_str(" — written to memory");
                }
                if ui
                    .button("▶ Run")
                    .on_hover_text(
                        "Assemble, write to memory and CALL the entry point (RET returns to where the machine was)",
                    )
                    .clicked()
                    && let Some(a) = d.assemble(symbols)
                {
                    match a.entry.or(a.chunks.first().map(|c| c.0)) {
                        Some(entry) => {
                            actions.push(Action::SetPaused(true));
                            actions.push(Action::Debug(DebugCmd::Write(a.chunks.clone())));
                            actions.push(Action::Debug(DebugCmd::Call(entry)));
                            actions.push(Action::Debug(DebugCmd::Run));
                            d.status.push_str(&format!(" — running from ${entry:04X}"));
                        }
                        None => d.status = "Nothing to run".into(),
                    }
                }
                if ui.button("Save .tap…").on_hover_text("A tape with a BASIC loader that runs the code").clicked()
                    && let Some(a) = d.assemble(symbols)
                {
                    let stem = d.path.as_ref().and_then(|p| p.file_stem()).map_or("program".into(), |s| s.to_string_lossy().into_owned());
                    if let Some(p) =
                        rfd::FileDialog::new().set_file_name(format!("{stem}.tap")).add_filter("TAP", &["tap"]).save_file()
                    {
                        match std::fs::write(&p, a.to_tap(&stem)) {
                            Ok(()) => d.status = format!("Tape saved: {}", p.display()),
                            Err(e) => d.status = format!("{}: {e}", p.display()),
                        }
                    }
                }
                if lang == Lang::Asm {
                    ui.toggle_value(&mut self.show_listing, "Listing");
                }
            }
            if in_project && lang != Lang::Text {
                if standalone {
                    ui.separator();
                }
                if ui.button(RichText::new("🔨 Build").strong()).on_hover_text(keys::with_key("Build the game project", Command::Build)).clicked() {
                    self.want_build = Some(false);
                }
                if ui
                    .button(RichText::new("▶ Build & Run").strong())
                    .on_hover_text(keys::with_key("Build the game project and run its tape", Command::BuildRun))
                    .clicked()
                {
                    self.want_build = Some(true);
                }
            } else if lang == Lang::C {
                ui.label(RichText::new("C builds as part of a game project").small().weak());
            }
            self.lang_toolbar(ui, lang);
        });
    }

    /// New, Open…, Save, Save as…, Save all.
    fn file_buttons(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, dirty: bool) {
        if ui.button("✚ New").on_hover_text(keys::with_key("A new untitled tab", Command::NewTab)).clicked() {
            self.new_tab();
        }
        if ui.button("📂 Open…").on_hover_text(format!("Open a file in a tab (or Go to file: {})", keys::hint(Command::QuickOpen))).clicked() {
            self.open_dialog(actions);
        }
        if ui.button("💾 Save").on_hover_text(keys::with_key("Save this tab", Command::Save)).clicked() {
            let had = self.docs[self.active].path.is_some();
            if self.docs[self.active].save_or_ask() && !had {
                actions.push(Action::AsmFileChanged);
            }
        }
        if ui.button("Save as…").clicked() {
            let d = &mut self.docs[self.active];
            let name = d.path.as_deref().map_or_else(|| "program.asm".to_string(), file_name);
            if let Some(p) = rfd::FileDialog::new()
                .set_file_name(name)
                .add_filter("Assembler source", &["asm"])
                .add_filter("C source", &["c", "h"])
                .add_filter("BASIC source", &["bas"])
                .save_file()
            {
                d.save_to(p);
                actions.push(Action::AsmFileChanged);
            }
        }
        if ui.add_enabled(dirty, egui::Button::new("Save all")).on_hover_text("Save every tab with unsaved changes").clicked() {
            self.save_all();
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let gutter = self.gutter.clone();
        // The language service's popups that arrived (U7.3b), and whether
        // the text had the keys (its F12, F2... act then).
        self.lang_view(ui.ctx());
        let mut focus = std::mem::take(&mut self.focus_code);
        let Some(d) = self.docs.get_mut(self.active) else { return };
        let edit_id = d.edit_id();
        if let Some(line) = d.jump_to.take() {
            // The line's start, in the middle of the view, with the keys.
            d.code.set_caret(Pos::new(line.saturating_sub(1), 0));
            d.code.reveal(true);
            d.cursor = d.line_start(line);
            focus = true;
        }
        if focus {
            // (Not in the frame of the click that asked: egui gives the
            // focus up for a click elsewhere, the tab's.)
            if ui.input(|i| i.pointer.any_click()) {
                self.focus_code = true;
            } else {
                ui.ctx().memory_mut(|m| m.request_focus(edit_id));
            }
        }
        // A match: selected and scrolled to (the find bar keeps the keys).
        if let Some((a, b)) = d.select.take() {
            d.code.select_offsets(a, b);
            d.code.reveal(true);
            d.cursor = b;
        }
        let area = ui.available_rect_before_wrap();
        self.editor_rect = area;
        let toggle = |line: usize| gutter.as_ref().map(|g| Action::Source(crate::emu::SourceCmd::Toggle { file: g.file.clone(), line: line as u32 + 1 }));
        // U7.4: views whose tab was closed go; the view in front shows the
        // tab in front (a tab clicked in the strip goes there).
        if let Some(s) = &mut self.split {
            let ids: Vec<u64> = self.docs.iter().map(|d| d.id).collect();
            for k in (0..s.panes.len()).rev() {
                if !ids.contains(&s.panes[k].tab) {
                    s.panes.remove(k);
                    if s.front > k || s.front >= s.panes.len() {
                        s.front = s.front.saturating_sub(1);
                    }
                }
            }
            if s.panes.len() < 2 {
                self.split = None;
            }
        }
        let front_id = self.docs[self.active].id;
        if let Some(k) = self.split.as_ref().map(|s| s.front)
            && self.split.as_ref().is_some_and(|s| s.panes[k].tab != front_id)
        {
            self.retarget_view(k, front_id);
        }
        if let Some(k) = self.split.as_ref().map(|s| s.front) {
            self.own_view(k);
        }
        let provider: &mut dyn CodeProvider = if self.demo_provider { &mut *self.provider } else { &mut self.lang };
        let Some(split) = self.split.as_mut() else {
            // One view.
            let d = &mut self.docs[self.active];
            let out = show_doc(d, ui, edit_id, gutter.as_ref(), provider, self.minimap && area.width() >= MINIMAP_MIN_W);
            d.cursor = d.code.caret_offset();
            self.view_rects = vec![area];
            actions.extend(out.gutter_click.and_then(toggle));
            self.drop_hint(ui, area);
            return;
        };
        // ---- U7.2, U7.4: 2 to 4 views: side by side, stacked or a grid ----
        let n = split.panes.len();
        let gap = 6.0;
        let real = real_layout(area, n, split.layout);
        let (rects, divs) = pane_rects(area, n, split.layout, &split.xs, &split.ys, gap);
        self.view_rects = rects.clone();
        ui.allocate_rect(area, egui::Sense::hover());
        // The dividers: dragged, the views on both sides resize (at least
        // 120 px each).
        for dv in &divs {
            let grab = if dv.vertical { egui::vec2(2.0, 0.0) } else { egui::vec2(0.0, 2.0) };
            let r = ui.interact(dv.rect.expand2(grab), egui::Id::unique(("editor-divider", dv.vertical, dv.index)), egui::Sense::drag());
            let hot = r.hovered() || r.dragged();
            if hot {
                ui.ctx().set_cursor_icon(if dv.vertical { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
            }
            ui.painter().rect_filled(dv.rect, 0.0, if hot { theme::ACCENT_TEXT.gamma_multiply(0.5) } else { theme::BG_STRIP });
            if r.dragged()
                && let Some(p) = r.interact_pointer_pos()
            {
                let count = if real == SplitLayout::Grid { 2 } else { n };
                let (v, pos, a, len) = if dv.vertical { (&mut split.xs, p.x, area.left(), area.width()) } else { (&mut split.ys, p.y, area.top(), area.height()) };
                let mut f = fracs(v, count);
                let min = (120.0 / len.max(1.0)).min(0.45);
                let lo = if dv.index == 0 { min } else { f[dv.index - 1] + min };
                let hi = if dv.index + 1 < f.len() { f[dv.index + 1] - min } else { 1.0 - min };
                f[dv.index] = ((pos - a) / len.max(1.0)).clamp(lo, hi.max(lo));
                *v = f;
            }
        }
        let mut act = None;
        let mut new_front = None;
        for k in 0..n {
            let front = k == split.front;
            let tab = split.panes[k].tab;
            let Some(i) = self.docs.iter().position(|d| d.id == tab) else { continue };
            let (name, dirty) = (self.docs[i].name(), self.docs[i].dirty());
            let view_r = side_header(ui, rects[k], &name, dirty, front, k, n, real, &mut act);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(view_r).layout(egui::Layout::top_down(egui::Align::Min)));
            let mm = self.minimap && view_r.width() >= MINIMAP_MIN_W;
            // A view without its tab's own state swaps its own in to draw.
            let mut v = split.panes[k].view.take();
            let d = &mut self.docs[i];
            let id = if v.is_some() { d.edit_id().with(("view", k)) } else { d.edit_id() };
            if let Some(v) = &mut v {
                d.code.swap_view(v);
            }
            let g = if tab == front_id { gutter.as_ref() } else { None };
            let out = show_doc(d, &mut child, id, g, provider, mm);
            if v.is_none() {
                d.cursor = d.code.caret_offset();
            }
            // Every other view of the tab follows this one's edits.
            let e = changes(&out.events);
            if !e.is_empty() {
                if let Some(v) = &mut v {
                    v.follow(&e);
                }
                for (j, p) in split.panes.iter_mut().enumerate() {
                    if j != k
                        && p.tab == tab
                        && let Some(pv) = &mut p.view
                    {
                        pv.follow(&e);
                    }
                }
            }
            if let Some(mut vv) = v {
                d.code.swap_view(&mut vv);
                split.panes[k].view = Some(vv);
            }
            if g.is_some() {
                actions.extend(out.gutter_click.and_then(toggle));
            }
            // A click in another view brings its tab to the front.
            if !front && out.response.has_focus() {
                new_front = Some(k);
            }
        }
        if let Some(k) = new_front {
            self.focus_view(k);
            self.focus_code = false;
            ui.ctx().memory_mut(|m| m.request_focus(self.docs[self.active].edit_id()));
        }
        match act {
            Some((k, SideAct::Close)) => self.close_view(k),
            Some((_, SideAct::Turn)) => {
                if let Some(s) = &mut self.split {
                    let next = match (s.layout, n) {
                        (SplitLayout::Row, _) => SplitLayout::Column,
                        (SplitLayout::Column, 3..) => SplitLayout::Grid,
                        _ => SplitLayout::Row,
                    };
                    self.set_split_layout(next);
                }
            }
            Some((_, SideAct::Add)) => self.add_view(),
            None => {}
        }
        self.drop_hint(ui, area);
    }

    /// While a tab is dragged over the views: where it would go.
    fn drop_hint(&self, ui: &egui::Ui, area: egui::Rect) {
        if self.tab_drag.is_none() {
            return;
        }
        let Some(p) = ui.ctx().pointer_interact_pos().filter(|p| area.contains(*p)) else { return };
        let r = match &self.split {
            Some(_) => self.view_rects.iter().copied().find(|r| r.contains(p)),
            None => {
                let far = if area.width() >= SPLIT_STACK_W { p.x > area.center().x } else { p.y > area.center().y };
                Some(if !far {
                    area
                } else if area.width() >= SPLIT_STACK_W {
                    egui::Rect::from_min_max(egui::pos2(area.center().x, area.top()), area.max)
                } else {
                    egui::Rect::from_min_max(egui::pos2(area.left(), area.center().y), area.max)
                })
            }
        };
        if let Some(r) = r {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("editor-drop")));
            painter.rect_filled(r.shrink(2.0), 4.0, theme::ACCENT.gamma_multiply(0.25));
            painter.rect_stroke(r.shrink(2.0), 4.0, egui::Stroke::new(2.0, theme::ACCENT_TEXT), egui::StrokeKind::Inside);
        }
    }
}

/// What a split view's header asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SideAct {
    Close,
    /// The next layout (side by side, top and bottom, a grid).
    Turn,
    /// Another view (U7.4).
    Add,
}

/// The edits among a view's events.
fn changes(events: &[code::CodeEvent]) -> Vec<code::Edit> {
    events.iter().filter_map(|e| if let code::CodeEvent::Changed(v) = e { Some(v.clone()) } else { None }).flatten().collect()
}

/// A split view's header: its number (Ctrl+1..4), its tab's name, ✖,
/// and on the last view the layout (↔ ↕ ⊞) and + (another view); the
/// rect left for the view.
#[allow(clippy::too_many_arguments)]
fn side_header(ui: &mut egui::Ui, r: egui::Rect, name: &str, dirty: bool, front: bool, k: usize, n: usize, layout: SplitLayout, act: &mut Option<(usize, SideAct)>) -> egui::Rect {
    let h = 20.0;
    let head = egui::Rect::from_min_size(r.min, egui::vec2(r.width(), h));
    ui.painter().rect_filled(head, 0.0, if front { theme::BG_CONTROL } else { theme::BG_STRIP });
    if front {
        ui.painter().rect_filled(egui::Rect::from_min_size(head.min, egui::vec2(3.0, h)), 0.0, theme::ACCENT_TEXT);
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(head.shrink2(egui::vec2(6.0, 1.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
    child.spacing_mut().item_spacing.x = 4.0;
    if child.small_button("✖").on_hover_text("Close this view").clicked() {
        *act = Some((k, SideAct::Close));
    }
    if k + 1 == n {
        let (icon, tip) = match layout {
            SplitLayout::Row => ("↕", "Top and bottom"),
            SplitLayout::Column if n >= 3 => ("⊞", "A grid"),
            SplitLayout::Column => ("↔", "Side by side"),
            SplitLayout::Grid => ("↔", "Side by side"),
        };
        if child.small_button(icon).on_hover_text(tip).clicked() {
            *act = Some((k, SideAct::Turn));
        }
        if n < MAX_VIEWS && child.small_button("+").on_hover_text("Another view of the tab in front").clicked() {
            *act = Some((k, SideAct::Add));
        }
    }
    // The number and name on the left, up to the buttons.
    let text = format!("{}  {name}{}", k + 1, if dirty { " ●" } else { "" });
    let color = if front { theme::TEXT_STRONG } else { theme::TEXT_WEAK };
    let name_r = egui::Rect::from_min_max(egui::pos2(head.left() + 8.0, head.top()), egui::pos2(child.min_rect().left() - 4.0, head.bottom()));
    if name_r.width() > 8.0 {
        let mut nui = ui.new_child(egui::UiBuilder::new().max_rect(name_r).layout(egui::Layout::left_to_right(egui::Align::Center)));
        nui.add(egui::Label::new(RichText::new(text).small().color(color)).truncate()).on_hover_text(if front {
            "The tab in front (the toolbar and keys act on it)"
        } else {
            "Click its text (or Ctrl+number): this view's tab comes to the front"
        });
    }
    egui::Rect::from_min_max(egui::pos2(r.left(), head.bottom()), r.max)
}

/// S6: the right-click menu's item for the memory budget.
pub const MOVE_ITEM: &str = "🗺 What would moving this to a bank save?";

impl Assembler {
    /// S6: the menu item on asm, C and BASIC tabs, and its choice.
    fn move_menu(&mut self) {
        for d in &mut self.docs {
            let on = matches!(d.lang(), Lang::C | Lang::Basic | Lang::Asm);
            if on && d.code.menu_extra.is_empty() {
                d.code.menu_extra.push(MOVE_ITEM.to_string());
            }
            if let Some((_, at)) = d.code.menu_chosen.take() {
                let line = d.code.buf.line(at.line.min(d.code.buf.line_count().saturating_sub(1))).to_string();
                let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
                let col = at.col.min(line.len());
                let start = line[..col].rfind(|c: char| !is_id(c)).map_or(0, |i| i + 1);
                let end = line[col..].find(|c: char| !is_id(c)).map_or(line.len(), |i| col + i);
                let word = line.get(start..end).unwrap_or("").to_string();
                self.want_move = Some((d.path.clone(), word, at.line));
            }
        }
    }
}

/// One view of a tab: its marks, find matches, colouring, folding and
/// provider.
fn show_doc(d: &mut Doc, ui: &mut egui::Ui, id: egui::Id, gutter: Option<&Gutter>, provider: &mut dyn CodeProvider, minimap: bool) -> code::CodeOutput {
    let mut marks = Marks::default();
    if let Some(g) = gutter {
        marks.breakpoints = g.breakpoints.iter().map(|(l, v)| ((*l as usize).saturating_sub(1), *v)).collect();
        marks.stopped = g.current.map(|l| (l as usize).saturating_sub(1));
        marks.click_hint = Some("Click: a breakpoint on this line (the Source tab)".into());
    }
    if let Some(Err(errors)) = &d.result {
        for e in errors {
            marks.errors.entry(e.line.saturating_sub(1)).or_default().push(format!("{}:{}: {}", e.line, e.column, e.message));
        }
    }
    // The language service's errors (U7.3b).
    for (l, m) in &d.lang_errors {
        marks.errors.entry(*l).or_default().extend(m.iter().cloned());
    }
    let matches = if d.find.open { d.matches() } else { Arc::new(Vec::new()) };
    let current = d.find.current;
    let lang = d.lang();
    let hl = move |t: &str, f: FontId| highlight_for(lang, t, f);
    let hl_line = move |s: u8, t: &str, f: FontId| highlight_line_for(lang, s, t, f);
    let label = format!("Editor: {}", d.name());
    let wrap = d.wrap;
    let view = CodeView::new(id, &mut d.code);
    // asm and plain text colour a line at a time; C and BASIC carry
    // state across lines (comments, ASM blocks): coloured incrementally
    // (U7.4).
    let view = if matches!(lang, Lang::Asm | Lang::Text) {
        view.highlight_lines((lang as usize, &hl))
    } else {
        view.highlight_stateful((lang as usize, &hl_line))
    };
    view.marks(&marks).find(&matches, current).provider(provider, d.id).label(label).folding(fold_lang(lang)).minimap(minimap).wrap(wrap).show(ui)
}

/// A change of replace in files, in one line: its number, the line with
/// the old text struck through (✖ colour) and the new text (✔ colour).
fn change_job(c: &nav::Change) -> LayoutJob {
    let font = FontId::monospace(12.0);
    let fmt = |color: Color32| TextFormat { font_id: font.clone(), color, ..Default::default() };
    let mut job = LayoutJob::default();
    job.append(&format!("{:>5}  ", c.line), 0.0, fmt(theme::TEXT_WEAK));
    let t = &c.text;
    let lead = (t.len() - t.trim_start().len()).min(c.col);
    let end = (c.col + c.old.len()).min(t.len());
    let first = |s: &str| s.lines().next().unwrap_or("").to_string();
    if t.is_char_boundary(c.col) && t.is_char_boundary(end) && t.is_char_boundary(lead) {
        job.append(&t[lead..c.col], 0.0, fmt(theme::TEXT_BODY));
        job.append(&first(&c.old), 0.0, TextFormat { strikethrough: egui::Stroke::new(1.0, theme::ERROR), ..fmt(theme::ERROR) });
        job.append(&first(&c.new), 0.0, TextFormat { underline: egui::Stroke::new(1.0, theme::OK), ..fmt(theme::OK) });
        job.append(&first(&t[end..]), 0.0, fmt(theme::TEXT_BODY));
    } else {
        job.append(t.trim(), 0.0, fmt(theme::TEXT_BODY));
    }
    job
}

/// One tab of the strip: its name (● changed) and ✖, as one widget so the
/// strip wraps whole tabs. Returns the tab's response and whether ✖ was
/// clicked.
fn tab_widget(ui: &mut egui::Ui, name: &str, dirty: bool, active: bool) -> (egui::Response, bool) {
    let shown: String = if name.chars().count() > 28 {
        let head: String = name.chars().take(26).collect();
        format!("{head}…")
    } else {
        name.to_string()
    };
    let label = if dirty { format!("{shown} ●") } else { shown };
    let font = egui::TextStyle::Button.resolve(ui.style());
    let color = if active { theme::TEXT_STRONG } else { theme::TEXT_BODY };
    let galley = ui.painter().layout_no_wrap(label.clone(), font.clone(), color);
    let x = ui.painter().layout_no_wrap("✖".into(), FontId::proportional(font.size * 0.8), theme::TEXT_WEAK);
    let pad = 6.0;
    let h = galley.size().y.max(x.size().y) + 6.0;
    // (Wider than the pane only clipped; a tab that doesn't fit the row's
    // rest goes to the next row.)
    let w = (pad + galley.size().x + 6.0 + x.size().x + pad).min(ui.max_rect().width().max(60.0));
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click_and_drag());
    let xr = egui::Rect::from_center_size(
        egui::pos2(rect.right() - pad - x.size().x / 2.0, rect.center().y),
        x.size() + egui::vec2(4.0, 4.0),
    );
    let over_x = resp.hover_pos().is_some_and(|p| xr.contains(p));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if active {
            theme::BG_CODE
        } else if resp.hovered() {
            theme::BG_CONTROL_HOVER
        } else {
            theme::BG_CONTROL
        };
        p.rect_filled(rect, 3.0, fill);
        if active {
            p.line_segment(
                [rect.left_bottom() + egui::vec2(2.0, -1.0), rect.right_bottom() + egui::vec2(-2.0, -1.0)],
                egui::Stroke::new(2.0, theme::ACCENT_TEXT),
            );
        }
        let text_rect = egui::Rect::from_min_max(rect.min, egui::pos2(xr.left() - 2.0, rect.max.y));
        p.with_clip_rect(text_rect.intersect(ui.clip_rect())).galley(
            egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if over_x {
            p.rect_filled(xr, 2.0, theme::BG_FAINT);
        }
        let xc = if over_x { theme::TEXT_STRONG } else { theme::TEXT_WEAK };
        p.galley(xr.center() - x.size() / 2.0, x, xc);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, &label));
    let closed = resp.clicked() && over_x;
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    (resp, closed)
}

/// The find bar and the go-to-line field, above the editor.
fn find_ui(d: &mut Doc, ui: &mut egui::Ui) {
    use egui::{Key, Modifiers};
    let find_id = egui::Id::unique(("asm-find", d.id));
    let goto_id = egui::Id::unique(("asm-goto", d.id));
    if let Some(mut text) = d.find.goto.take() {
        let mut keep = true;
        ui.horizontal(|ui| {
            ui.label("Go to line:");
            if d.find.had_keys && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                keep = false;
                return;
            }
            let r = ui.add(egui::TextEdit::singleline(&mut text).id(goto_id).desired_width(60.0).hint_text("line"));
            if d.find.focus {
                r.request_focus();
                d.find.focus = false;
            }
            let lines = d.text().lines().count().max(1);
            ui.label(RichText::new(format!("of {lines}")).weak());
            // (Taken, so the editor given the keys doesn't type it.)
            if r.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                if let Ok(n) = text.trim().parse::<usize>() {
                    d.jump_to = Some(n.clamp(1, lines));
                }
                keep = false;
            }
            if ui.small_button("✖").on_hover_text("Close (Esc)").clicked() {
                keep = false;
            }
            d.find.had_keys = r.has_focus();
        });
        if keep {
            d.find.goto = Some(text);
        }
        return;
    }
    if !d.find.open {
        return;
    }
    let replace_id = egui::Id::unique(("asm-replace", d.id));
    let had = d.find.had_keys;
    let mut keys = false;
    ui.horizontal_wrapped(|ui| {
        ui.label("Find:");
        if had && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            d.find.open = false;
            d.find.had_keys = false;
            return;
        }
        let back = had && ui.memory(|m| m.has_focus(find_id)) && ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter));
        // One row in a wide pane; in a narrow one the options wrap below.
        let wide = ui.available_width() >= 600.0;
        let w = if wide { (ui.available_width() - 330.0).clamp(120.0, 300.0) } else { (ui.available_width() - 110.0).max(70.0) };
        let r = ui.add(egui::TextEdit::singleline(&mut d.find.query).id(find_id).desired_width(w).hint_text("text"));
        if d.find.focus {
            r.request_focus();
            d.find.focus = false;
        }
        if r.changed() {
            // As you type: the first match from the cursor.
            d.find.current = None;
            d.find_step(true);
        }
        if back {
            d.find_step(false);
            r.request_focus();
        } else if r.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            d.find_step(true);
            r.request_focus();
        }
        keys |= r.has_focus();
        if ui.small_button("⏶").on_hover_text("Previous (Shift+Enter)").clicked() {
            d.find_step(false);
        }
        if ui.small_button("⏷").on_hover_text("Next (Enter)").clicked() {
            d.find_step(true);
        }
        let o = d.find.opts;
        ui.toggle_value(&mut d.find.opts.case, RichText::new("Aa").monospace()).on_hover_text("Match case");
        ui.toggle_value(&mut d.find.opts.word, RichText::new("W").monospace()).on_hover_text("Whole words only");
        ui.toggle_value(&mut d.find.opts.regex, RichText::new(".*").monospace())
            .on_hover_text("Regular expression ($1 in the replacement is the first group)");
        if d.find.opts != o {
            d.find.current = None;
            d.find_step(true);
        }
        let count = d.find_count();
        let bad = count == "not found" || count.starts_with('✖');
        let color = if bad { theme::ERROR } else { theme::TEXT_WEAK };
        ui.add(egui::Label::new(RichText::new(count).color(color)).truncate());
        let mut rep = d.find.replace.is_some();
        if ui.toggle_value(&mut rep, "Replace").on_hover_text(keys::with_key("Replace matches", Command::Replace)).changed() {
            d.find.replace = rep.then(String::new);
        }
        if ui.small_button("✖").on_hover_text("Close (Esc)").clicked() {
            d.find.open = false;
        }
    });
    if d.find.open
        && let Some(mut with) = d.find.replace.take()
    {
        ui.horizontal_wrapped(|ui| {
            ui.label("Replace:");
            let wide = ui.available_width() >= 600.0;
            let w = if wide { (ui.available_width() - 330.0).clamp(120.0, 300.0) } else { (ui.available_width() - 190.0).max(70.0) };
            let r = ui.add(egui::TextEdit::singleline(&mut with).id(replace_id).desired_width(w).hint_text("with"));
            keys |= r.has_focus();
            d.find.replace = Some(with.clone());
            let enter = r.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            if ui.button("Replace").on_hover_text("Replace the match shown, then show the next (Enter)").clicked() || enter {
                d.replace_one();
                if enter {
                    r.request_focus();
                }
            }
            if ui.button("All").on_hover_text("Replace every match (one undo step)").clicked() {
                d.replace_all();
            }
        });
        if d.find.replace.is_none() {
            d.find.replace = Some(with);
        }
    }
    d.find.had_keys = keys;
}

/// The find bar (Ctrl+F: Enter next, Shift+Enter previous, Esc closes) and
/// the go-to-line field (Ctrl+G).
#[derive(Default)]
struct Find {
    open: bool,
    query: String,
    /// Match case, whole words, regular expression (U7.1).
    opts: FindOpts,
    /// The replace field (Ctrl+H) is open with this text.
    replace: Option<String>,
    /// The query is not a valid regular expression: why.
    error: Option<String>,
    /// The matches for (the text's version, the query, the options).
    cache: Option<(u64, String, FindOpts, Arc<Vec<(usize, usize)>>)>,
    /// The match shown (index into the matches).
    current: Option<usize>,
    /// Give the field the keyboard next frame.
    focus: bool,
    goto: Option<String>,
    /// One of the fields had the keys last frame (egui lets go of them on
    /// Esc before the field sees it).
    had_keys: bool,
}

/// Where `needle` occurs in `hay` (ASCII case ignored; byte ranges, not
/// overlapping).
#[cfg(test)]
pub fn find_all(hay: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let (h, n) = (hay.to_ascii_lowercase(), needle.to_ascii_lowercase());
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = h[at..].find(&n) {
        out.push((at + i, at + i + n.len()));
        at += i + n.len();
    }
    out
}

/// The editor's gutter when its file is part of the built project (the
/// Source tab's breakpoints, compilers M5): click a line number to toggle a
/// breakpoint; the line stopped on is marked.
#[derive(Clone, Debug, Default)]
pub struct Gutter {
    /// Project-relative path (as in the debug info).
    pub file: String,
    /// Line -> (enabled, has a condition).
    pub breakpoints: std::collections::HashMap<u32, (bool, bool)>,
    pub current: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferrite-editor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn example_assembles() {
        let a = z80_asm::assemble(super::EXAMPLE).expect("example assembles");
        assert_eq!(a.entry, Some(0x8000));
        assert!(a.symbols.iter().any(|(n, _)| n == "start.print"));
    }

    #[test]
    fn highlight_covers_text() {
        let src = super::EXAMPLE;
        let job = super::highlight(src, egui::FontId::monospace(13.0));
        assert_eq!(job.text, src);
    }

    const BASIC: &str = "10 REM a test\n#define N 3\nDIM a AS UByte = $FF ' comment\nloop: PRINT \"say \"\"hi\"\"\"; a\nASM\n    ld a,(ix+4) ; arg\nEND ASM\nGOTO loop\n";

    fn colour_of(job: &LayoutJob, w: &str) -> Color32 {
        let at = job.text.find(w).unwrap();
        job.sections.iter().find(|s| (s.byte_range.start.0..s.byte_range.end.0).contains(&at)).unwrap().format.color
    }

    #[test]
    fn basic_highlight_covers_text() {
        let job = super::highlight_basic(BASIC, egui::FontId::monospace(13.0));
        assert_eq!(job.text, BASIC);
        assert_eq!(colour_of(&job, "DIM"), super::C_MNEMONIC);
        assert_eq!(colour_of(&job, "REM"), super::C_COMMENT);
        assert_eq!(colour_of(&job, "' comment"), super::C_COMMENT);
        assert_eq!(colour_of(&job, "$FF"), super::C_NUMBER);
        assert_eq!(colour_of(&job, "loop:"), super::C_LABEL);
        assert_eq!(colour_of(&job, "\"say"), super::C_STRING);
        assert_eq!(colour_of(&job, "#define"), super::C_DIRECTIVE);
        assert_eq!(colour_of(&job, "ld"), super::C_MNEMONIC);
        assert_eq!(colour_of(&job, "; arg"), super::C_COMMENT);
    }

    /// C: keywords, types, strings, numbers, both comments, the
    /// preprocessor and calls, the whole text covered (UTF-8 too).
    #[test]
    fn c_highlight_covers_text() {
        let src = "#include \"kit.h\" // the Kit\n/* a\n   comment */\nstatic uint8_t lives = 0x03;\n\
                   int main(void) {\n    char c = '\\'';\n    while (1) { kit_frame(); }\n    return 42; // é done\n}\n\"unterminated é\n";
        let job = super::highlight_c(src, egui::FontId::monospace(13.0));
        assert_eq!(job.text, src);
        let covered: usize = job.sections.iter().map(|s| s.byte_range.end.0 - s.byte_range.start.0).sum();
        assert_eq!(covered, src.len());
        assert_eq!(colour_of(&job, "#include"), super::C_DIRECTIVE);
        assert_eq!(colour_of(&job, "// the Kit"), super::C_COMMENT);
        assert_eq!(colour_of(&job, "   comment */"), super::C_COMMENT);
        assert_eq!(colour_of(&job, "static"), super::C_MNEMONIC);
        assert_eq!(colour_of(&job, "uint8_t"), super::C_REGISTER);
        assert_eq!(colour_of(&job, "0x03"), super::C_NUMBER);
        assert_eq!(colour_of(&job, "main"), super::C_LABEL);
        assert_eq!(colour_of(&job, "'\\''"), super::C_STRING);
        assert_eq!(colour_of(&job, "while"), super::C_MNEMONIC);
        assert_eq!(colour_of(&job, "kit_frame"), super::C_LABEL);
        assert_eq!(colour_of(&job, "42"), super::C_NUMBER);
        assert_eq!(colour_of(&job, "lives"), super::C_TEXT);
        assert_eq!(Lang::of(Some(Path::new("a/main.c"))), Lang::C);
        assert_eq!(Lang::of(Some(Path::new("kit.H"))), Lang::C);
        assert_eq!(Lang::of(Some(Path::new("x.bas"))), Lang::Basic);
        assert_eq!(Lang::of(Some(Path::new("x.inc"))), Lang::Asm);
        assert_eq!(Lang::of(Some(Path::new("README.md"))), Lang::Text);
        assert_eq!(Lang::of(None), Lang::Asm);
    }

    /// A BASIC file in the editor compiles with zxc: Run and Save .tap get
    /// an image and an entry; errors point at the line.
    #[test]
    fn basic_files_compile() {
        let dir = temp("bas");
        let p = dir.join("hello.bas");
        std::fs::write(&p, "PRINT \"hello\"\n").unwrap();
        let mut a = super::Assembler::new(Some(p.clone()), None);
        let mut syms = crate::symbols::Symbols::default();
        let d = &mut a.docs[0];
        let out = d.assemble(&mut syms).expect("compiles");
        assert!(out.entry.is_some() && !out.chunks.is_empty());
        assert!(d.status.starts_with("OK"), "{}", d.status);
        d.set_text("PRINT \"hello\"\nx = \n");
        assert!(d.assemble(&mut syms).is_none());
        let Some(Err(e)) = &d.result else { panic!() };
        assert_eq!(e[0].line, 2, "{e:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "Edit" on an AI proposal: the proposed text, unsaved, over the file
    /// on disk; with other changes in the file's tab, it opens beside it.
    #[test]
    fn proposals_open_unsaved() {
        let dir = temp("prop");
        let p = dir.join("main.asm");
        std::fs::write(&p, "nop\n").unwrap();
        let mut a = super::Assembler::new(None, None);
        a.edit_proposal(&p, "halt\n");
        assert_eq!((a.source(), a.path()), ("halt\n", Some(p.as_path())));
        assert!(a.doc().unwrap().dirty(), "not saved until the user saves");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "nop\n");
        assert_eq!(a.docs.len(), 2, "the example's tab stays");
        // Another proposal for the same file, its tab changed: beside it.
        a.edit_proposal(&p, "ret\n");
        assert_eq!(a.docs.len(), 3);
        assert_eq!(a.source(), "ret\n");
        assert_eq!(a.path(), None, "Save asks where (offering main.asm)");
        assert_eq!(a.doc().unwrap().suggest.as_deref(), Some(p.as_path()));
        assert!(a.docs.iter().any(|d| d.text() == "halt\n"), "the first proposal is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_all_ignores_case() {
        assert_eq!(super::find_all("LD a,1\nld b,2", "ld"), vec![(0, 2), (7, 9)]);
        assert!(super::find_all("nop", "").is_empty());
        // The Editor's matcher finds the same (U7.1: CodeView marks them).
        let o = crate::ui::code::find::FindOpts::default();
        assert_eq!(crate::ui::code::find::find_matches("LD a,1\nld b,2", "ld", o), vec![(0, 2), (7, 9)]);
    }

    /// U1-9: Ctrl+F finds (Enter next, Esc closes, the tool keeps the
    /// keys), Ctrl+G goes to a line, and the title shows ● once changed.
    #[test]
    fn find_and_go_to_line() {
        use crate::config::{TabId, UiMode};
        use crate::script::Harness;
        let mut h = Harness::new(UiMode::Studio);
        h.ui.open_tab(TabId::Assembler);
        assert_eq!(h.ui.assembler.title(), "Editor", "the untouched example has no ●");
        let failures = h.run(
            "wait 3\nclick \"Assemble\"\nwait 2\nkey Ctrl+F\nwait 2\nexpect text \"Find:\"\ntype ld\nwait 2\n\
             expect text \"1 of 6\"\nkey Enter\nwait 2\nexpect text \"2 of 6\"\n\
             key Shift+Enter\nwait 2\nexpect text \"1 of 6\"\nkey Backspace\nkey Backspace\ntype djnz\nwait 2\n\
             expect text \"1 of 1\"\nkey Escape\nwait 2\nexpect no-text \"Find:\"\nexpect focus tool\n\
             key Ctrl+G\nwait 2\nexpect text \"Go to line:\"\ntype 12\nkey Enter\nwait 3\nexpect no-text \"Go to line:\"",
            300,
        );
        assert!(failures.is_empty(), "{failures:?}");
        let d = h.ui.assembler.doc().unwrap();
        assert_eq!(d.text()[..d.cursor].matches('\n').count() + 1, 12);
        assert_eq!(d.text(), super::EXAMPLE, "nothing typed into the text");
        h.ui.assembler.docs[0].append("nop\n");
        assert_eq!(h.ui.assembler.title(), "Editor ●");
    }

    /// The user's report: with changed tabs open, main.c could not be
    /// opened. Opening never fails for other tabs' changes: each file gets
    /// its tab (or its open tab comes to the front), graphics inserts go
    /// into the asm tab in front or a new one.
    #[test]
    fn opening_is_never_refused() {
        let d = temp("open");
        let names = ["demo1.asm", "demo2.asm", "demo3.asm", "main.c", "notes.md", "game.bas"];
        for n in names {
            std::fs::write(d.join(n), format!("; {n}\n")).unwrap();
        }
        let mut a = Assembler::new(None, None);
        // An untitled text with changes (a graphics insert) first.
        a.insert_text("sprite: db 1,2,3\n");
        assert!(a.doc().unwrap().dirty());
        for (k, n) in names.iter().enumerate() {
            a.open_at(&d.join(n), 1).unwrap_or_else(|e| panic!("{n}: {e}"));
            assert_eq!(a.path(), Some(d.join(n).as_path()));
            // Change every other file as it opens.
            if k % 2 == 0 {
                a.doc_mut().unwrap().append("nop\n");
            }
        }
        assert_eq!(a.docs.len(), 1 + names.len());
        // Again: the open tab comes to the front, no second tab; its
        // changes are kept.
        a.open_at(&d.join("demo1.asm"), 2).unwrap();
        assert_eq!(a.docs.len(), 1 + names.len());
        assert_eq!(a.source(), "; demo1.asm\nnop\n");
        assert_eq!(a.doc().unwrap().jump_to, Some(2));
        // The same file by another path.
        a.open_at(&d.join("sub/../main.c"), 1).unwrap_or(());
        a.open_at(&d.join(".").join("main.c"), 1).unwrap();
        assert_eq!(a.path().unwrap().file_name().unwrap(), "main.c");
        assert_eq!(a.docs.len(), 1 + names.len(), "the same file is not opened twice");
        // A graphics insert while a C file is in front: a new tab.
        a.insert_text("tile: db 0\n");
        assert_eq!(a.docs.len(), 2 + names.len());
        assert_eq!(a.doc().unwrap().lang(), Lang::Asm);
        assert!(a.source().contains("tile: db 0"));
        // ...and with an asm file in front: into it.
        a.open_at(&d.join("demo2.asm"), 1).unwrap();
        a.insert_text("more: db 1\n");
        assert_eq!(a.docs.len(), 2 + names.len());
        assert!(a.source().starts_with("; demo2.asm\n") && a.source().contains("more: db 1"));
        // A missing file is the only failure.
        assert!(a.open_at(&d.join("gone.asm"), 1).is_err());
        // The Files tree's marks: open files, and which have changes.
        let marks = a.file_marks();
        assert_eq!(marks.get(&d.join("demo1.asm")), Some(&true));
        assert_eq!(marks.get(&d.join("demo2.asm")), Some(&true));
        assert_eq!(marks.get(&d.join("notes.md")), Some(&true));
        assert_eq!(marks.get(&d.join("main.c")), Some(&false));
        assert_eq!(marks.get(&d.join("gone.asm")), None);
        assert_eq!(a.dirty_under(Some(&d)).len(), 4, "demo1, demo2, demo3, notes.md");
        assert!(a.dirty_under(None).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Closing a changed tab asks: Cancel keeps it, Don't save closes it,
    /// Save writes the file and closes it. Close others asks for each.
    #[test]
    fn close_asks_for_changes() {
        let d = temp("close");
        for n in ["a.asm", "b.asm", "c.asm"] {
            std::fs::write(d.join(n), "nop\n").unwrap();
        }
        let mut a = Assembler::empty();
        for n in ["a.asm", "b.asm", "c.asm"] {
            a.open_at(&d.join(n), 1).unwrap();
        }
        // A saved tab closes at once.
        a.close_active();
        assert_eq!(a.docs.len(), 2);
        assert!(!a.modal_open());
        assert_eq!(a.path(), Some(d.join("b.asm").as_path()), "the most recently used comes to the front");
        a.doc_mut().unwrap().append("halt\n");
        a.close_active();
        assert!(a.modal_open(), "a changed tab asks");
        assert_eq!(a.docs.len(), 2);
        a.answer_close(CloseAnswer::Cancel);
        assert!(!a.modal_open());
        assert_eq!(a.docs.len(), 2, "Cancel keeps it");
        assert_eq!(a.source(), "nop\nhalt\n");
        a.close_active();
        a.answer_close(CloseAnswer::Save);
        assert_eq!(a.docs.len(), 1);
        assert_eq!(std::fs::read_to_string(d.join("b.asm")).unwrap(), "nop\nhalt\n", "Save wrote it");
        // Close others: the changed ones ask, one at a time.
        a.open_at(&d.join("b.asm"), 1).unwrap();
        a.open_at(&d.join("c.asm"), 1).unwrap();
        a.docs[0].append("x\n"); // a.asm
        a.docs[1].append("y\n"); // b.asm
        let keep = a.find_doc(&d.join("c.asm")).unwrap();
        a.close_others(keep);
        assert!(a.modal_open());
        assert_eq!(a.path(), Some(d.join("a.asm").as_path()), "the tab asked about is shown");
        a.answer_close(CloseAnswer::Discard);
        assert!(a.modal_open(), "then the next one");
        assert_eq!(a.path(), Some(d.join("b.asm").as_path()));
        a.answer_close(CloseAnswer::Cancel);
        assert!(!a.modal_open(), "Cancel stops closing");
        assert_eq!(a.docs.len(), 2);
        assert_eq!(std::fs::read_to_string(d.join("a.asm")).unwrap(), "nop\n", "Don't save left the file");
        // Close saved: only tabs without changes.
        a.close_saved();
        assert_eq!(a.docs.len(), 1);
        assert_eq!(a.path(), Some(d.join("b.asm").as_path()));
        // The last tab closes too: the Editor is empty.
        a.close_active();
        a.answer_close(CloseAnswer::Discard);
        assert!(a.docs.is_empty() && a.text().is_empty() && a.path().is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// New opens an untitled tab; nothing is thrown away.
    #[test]
    fn new_never_discards() {
        let mut a = Assembler::new(None, None);
        a.docs[0].set_text("my work\n");
        a.new_tab();
        a.new_tab();
        assert_eq!(a.docs.len(), 3);
        assert_eq!(a.docs[0].text(), "my work\n");
        let names: Vec<String> = a.docs.iter().map(Doc::name).collect();
        assert_eq!(names, ["Untitled 1", "Untitled 2", "Untitled 3"]);
        assert_eq!(a.text(), "", "the new tab is in front");
        assert!(!a.doc().unwrap().dirty(), "an empty untitled tab has nothing to lose");
        // Closing an empty untitled tab does not ask.
        a.close_active();
        assert!(!a.modal_open() && a.docs.len() == 2);
    }

    /// Ctrl+Tab goes through the tabs most recently used first.
    #[test]
    fn mru_order() {
        let d = temp("mru");
        let mut a = Assembler::empty();
        for n in ["a.asm", "b.asm", "c.asm"] {
            std::fs::write(d.join(n), n).unwrap();
            a.open_at(&d.join(n), 1).unwrap();
        }
        let front = |a: &Assembler| a.doc().unwrap().name();
        assert_eq!(front(&a), "c.asm");
        a.mru_step(true);
        a.commit_walk();
        assert_eq!(front(&a), "b.asm", "Ctrl+Tab: the one used before");
        a.mru_step(true);
        a.commit_walk();
        assert_eq!(front(&a), "c.asm", "again: back and forth between the last two");
        a.mru_step(true);
        a.mru_step(true);
        a.commit_walk();
        assert_eq!(front(&a), "a.asm", "Tab twice with Ctrl held: the third");
        a.mru_step(false);
        a.commit_walk();
        assert_eq!(front(&a), "b.asm", "Ctrl+Shift+Tab: the least recently used");
        // Back and forward through the cursor history.
        let at = |a: &Assembler| (a.doc().unwrap().name(), a.doc().unwrap().cursor);
        a.open_at(&d.join("c.asm"), 1).unwrap();
        a.docs.iter_mut().for_each(|x| x.select = None);
        a.nav_back();
        assert_eq!(at(&a).0, "b.asm");
        a.nav_back();
        assert_eq!(at(&a).0, "a.asm");
        a.nav_forward();
        assert_eq!(at(&a).0, "b.asm");
        a.nav_forward();
        assert_eq!(at(&a).0, "c.asm");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// U7.3c: an untitled text's language from its content, on the real
    /// files (read, never written).
    #[test]
    fn sniff_real_files() {
        let g = crate::ui::code::lang::tests::games();
        let read = |p: &str| std::fs::read_to_string(g.join(p)).unwrap();
        assert_eq!(Lang::sniff(&read("kit/demo-c/main.c")), Lang::C);
        assert_eq!(Lang::sniff(&read("skerry-bas/main.bas")), Lang::Basic);
        assert_eq!(Lang::sniff(&read("kit/sprites.asm")), Lang::Asm);
        assert_eq!(Lang::sniff(&read("kit/README.md")), Lang::Text);
        assert_eq!(Lang::sniff(EXAMPLE), Lang::Asm);
        assert_eq!(Lang::sniff("10 PRINT \"HELLO\"\n20 GO TO 10\n"), Lang::Basic);
        assert_eq!(Lang::sniff("int main(void)\n{\n    return 0;\n}\n"), Lang::C);
        assert_eq!(Lang::sniff("start:  ld a,2\n        out (254),a\n        ret\n"), Lang::Asm);
        assert_eq!(Lang::sniff(""), Lang::Text);
        // Every C, BASIC, asm and Markdown file of the games: as its name says.
        let mut stack = vec![g.clone()];
        let (mut n, mut wrong) = (0, Vec::new());
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if !p.ends_with("build") {
                        stack.push(p);
                    }
                    continue;
                }
                let ext = p.extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                let Ok(t) = std::fs::read_to_string(&p) else { continue };
                if !["c", "h", "bas", "asm", "md"].contains(&ext.as_str()) {
                    continue;
                }
                n += 1;
                // An untitled buffer containing only a single comment has too little
                // evidence to identify its language. A named file uses its extension.
                let named = Lang::of(Some(&p));
                let line = t.trim();
                let lone_comment = !line.contains('\n') && match named {
                    Lang::C => line.starts_with("//")
                        || line.strip_prefix("/*").and_then(|s| s.split_once("*/"))
                            .is_some_and(|(_, rest)| rest.is_empty()),
                    Lang::Asm => line.starts_with(';'),
                    _ => false,
                };
                let want = if lone_comment { Lang::Text } else { named };
                let got = Lang::sniff(&t);
                if got != want {
                    wrong.push(format!("{}: {got:?}, not {want:?}", p.display()));
                }
            }
        }
        assert!(n > 50 && wrong.is_empty(), "{n} files: {wrong:#?}");
    }

    /// The user's case: the Kit demo's C restored from the old single
    /// buffer into an untitled tab is C (colours, folding, symbols, the
    /// language service's checks: one clear diagnostic for the missing
    /// generated headers, not an asm error a line); a choice in the status
    /// line overrides it; Save as with an extension takes over.
    #[test]
    fn untitled_c_tab() {
        let text = std::fs::read_to_string(crate::ui::code::lang::tests::games().join("kit/demo-c/main.c")).unwrap();
        let kit_include = text.lines().position(|line| line == "#include \"kit.h\"").unwrap();
        let mut a = Assembler::new(None, Some(text.clone()));
        let d = a.doc().unwrap();
        assert!(d.path.is_none());
        assert_eq!(d.lang(), Lang::C);
        assert_eq!(d.code.fold_lang(), code::FoldLang::C);
        let job = highlight_for(d.lang(), d.text(), egui::FontId::monospace(13.0));
        assert_eq!(colour_of(&job, "static"), super::C_MNEMONIC);
        assert!(nav::symbols(d.text(), d.lang()).iter().any(|s| s.name == "draw_map" && s.kind == "function"));
        // The service, as the Editor's frames drive it.
        let ctx = egui::Context::default();
        a.lang_frame(&ctx);
        let (id, v) = (a.docs[0].id, a.docs[0].code.buf.version());
        crate::ui::code::lang::tests::wait_for(&mut a.lang, "the C check", |s| s.checked(id, v));
        let diags = a.lang.diagnostics(id, v);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!((diags[0].source, diags[0].line), ("c", kit_include), "on #include \"kit.h\": {diags:?}");
        assert!(!a.lang.flood(id, v));
        // Chosen: asm (floods: the first few marked), then Text (no checks).
        a.docs[0].set_lang_choice(Some(Lang::Asm));
        assert_eq!(a.docs[0].code.fold_lang(), code::FoldLang::Asm);
        a.lang_frame(&ctx);
        crate::ui::code::lang::tests::wait_for(&mut a.lang, "the asm check", |s| s.checked(id, v));
        assert!(a.lang.flood(id, v));
        a.lang_view(&ctx);
        assert!(a.docs[0].lang_errors.len() <= crate::ui::code::lang::FLOOD_SHOWN, "not a ✖ on every row");
        a.docs[0].set_lang_choice(Some(Lang::Text));
        a.lang_frame(&ctx);
        assert!(!a.lang.covers(id) && a.lang.diagnostics(id, v).is_empty());
        // Detect again.
        a.docs[0].set_lang_choice(None);
        assert_eq!(a.docs[0].lang(), Lang::C);
        // Save as: the extension decides.
        let dir = temp("untitled-c");
        a.docs[0].set_lang_choice(Some(Lang::Basic));
        assert!(a.docs[0].save_to(dir.join("x.asm")));
        assert_eq!((a.docs[0].lang(), a.docs[0].lang_choice), (Lang::Asm, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The tabs, the one in front, cursors and unsaved text survive a
    /// restart; the user's files are not written.
    #[test]
    fn session_round_trip() {
        let d = temp("session");
        let data = d.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(d.join("main.c"), "int main(void) { return 0; }\n").unwrap();
        std::fs::write(d.join("game.asm"), "nop\nnop\nret\n").unwrap();
        let mut a = Assembler::empty();
        a.open_at(&d.join("main.c"), 1).unwrap();
        a.doc_mut().unwrap().append("// changed\n");
        a.open_at(&d.join("game.asm"), 1).unwrap();
        a.doc_mut().unwrap().cursor = 4;
        a.new_tab();
        a.doc_mut().unwrap().set_text("untitled work\n");
        a.new_tab();
        a.activate(1);
        let cfg = a.session(&data);
        assert!(cfg.saved);
        assert_eq!(cfg.tabs.len(), 4);
        assert_eq!(cfg.active, 1);
        assert_eq!(std::fs::read_to_string(d.join("main.c")).unwrap(), "int main(void) { return 0; }\n", "not written");
        // Through the settings file's format.
        let toml = toml::to_string(&cfg).unwrap();
        let cfg: EditorCfg = toml::from_str(&toml).unwrap();
        let b = Assembler::restore(&cfg, &data);
        let names: Vec<String> = b.docs.iter().map(Doc::name).collect();
        assert_eq!(names, ["main.c", "game.asm", "Untitled 1", "Untitled 2"]);
        assert_eq!(b.docs[0].text(), "int main(void) { return 0; }\n// changed\n");
        assert!(b.docs[0].dirty(), "still unsaved");
        assert!(!b.docs[1].dirty());
        assert_eq!(b.docs[2].text(), "untitled work\n");
        assert_eq!(b.active, 1);
        assert_eq!(b.docs[1].cursor, 4, "the cursor is back");
        assert_eq!(b.docs[1].select, Some((4, 4)), "and shown");
        assert!(b.recent.iter().any(|p| p.ends_with("game.asm")));
        assert_eq!(b.docs[2].lang_choice, None);
        let mut b = b;
        assert_eq!(b.untitled_name(), "Untitled 3", "new tabs don't reuse names");
        // U7.3c: an untitled tab's chosen language too (old sessions,
        // without it, load: detected).
        b.docs[2].set_lang_choice(Some(Lang::Basic));
        b.docs[3].set_lang_choice(Some(Lang::Text));
        let cfg3 = b.session(&data);
        assert_eq!(cfg3.tabs.iter().map(|t| t.lang.as_deref()).collect::<Vec<_>>(), [None, None, Some("basic"), Some("text")]);
        let cfg3: EditorCfg = toml::from_str(&toml::to_string(&cfg3).unwrap()).unwrap();
        let r = Assembler::restore(&cfg3, &data);
        assert_eq!((r.docs[2].lang(), r.docs[3].lang()), (Lang::Basic, Lang::Text));
        assert_eq!(r.docs[2].lang_choice, Some(Lang::Basic));
        let old: EditorTabCfg = toml::from_str("label = \"Untitled 1\"\ncursor = 0\n").unwrap();
        assert_eq!(old.lang, None);
        // A second save drops the old autosaves.
        let mut c = Assembler::restore(&cfg, &data);
        c.docs.retain(|x| !x.dirty());
        let cfg2 = c.session(&data);
        assert!(cfg2.tabs.iter().all(|t| t.autosave.is_none()));
        let left = std::fs::read_dir(data.join("editor")).unwrap().count();
        assert_eq!(left, 0, "no stale autosave files");
        // Before tabs (old settings): the file and the autosaved buffer.
        let old = Assembler::new(Some(d.join("game.asm")), Some("old buffer\n".into()));
        assert_eq!((old.docs.len(), old.source()), (1, "old buffer\n"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A build with changed project files in the Editor asks first: Save
    /// and build saves them, then builds; with "Always save before
    /// building" they are saved without a question. Files outside the
    /// project don't count.
    #[test]
    fn build_asks_to_save_first() {
        use crate::config::{TabId, UiMode};
        use crate::script::Harness;
        let d = temp("build");
        let manifest =
            crate::project::create_named(&d.join("game"), "game", crate::project::Template::Minimal, zx_pack::Target::Spectrum48k)
                .unwrap();
        let main = manifest.parent().unwrap().join("main.asm");
        let outside = d.join("notes.asm");
        std::fs::write(&outside, "; mine\n").unwrap();
        let mut h = Harness::new(UiMode::Studio);
        h.ui.open_project(&manifest, &mut h.cfg).unwrap();
        h.ui.open_tab(TabId::Assembler);
        h.ui.assembler.open_at(&outside, 1).unwrap();
        h.ui.assembler.doc_mut().unwrap().append("; not built\n");
        h.ui.assembler.open_at(&main, 1).unwrap();
        h.ui.assembler.doc_mut().unwrap().append("; changed\n");
        h.ui.project.request_build(false);
        let f = h.run(
            "wait 5\nexpect text \"Save before building?\"\nexpect text \"Always save before building\"\n\
             click \"Save and build\"\nwait 10\nexpect no-text \"Save before building?\"",
            200,
        );
        assert!(f.is_empty(), "{f:?}");
        assert!(std::fs::read_to_string(&main).unwrap().ends_with("; changed\n"), "saved");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "; mine\n", "a file outside the project is left alone");
        assert!(h.ui.project.pending_build().is_none(), "and built");
        // Cancel: no build, nothing saved.
        h.ui.assembler.doc_mut().unwrap().append("; more\n");
        h.ui.project.request_build(true);
        let f = h.run("wait 5\nexpect text \"Save before building?\"\nclick \"Cancel\"\nwait 5\nexpect no-text \"Save before building?\"", 100);
        assert!(f.is_empty(), "{f:?}");
        assert!(!std::fs::read_to_string(&main).unwrap().ends_with("; more\n"));
        // Always save before building: no question.
        h.cfg.studio.save_before_build = true;
        h.ui.project.request_build(false);
        let f = h.run("wait 5\nexpect no-text \"Save before building?\"", 50);
        assert!(f.is_empty(), "{f:?}");
        assert!(std::fs::read_to_string(&main).unwrap().ends_with("; more\n"), "saved without asking");
        let _ = std::fs::remove_dir_all(&d);
    }

    // ---- The Editor drawn in a pane of each width ----

    fn texts(out: &egui::FullOutput) -> Vec<(String, egui::Rect, egui::Rect)> {
        fn walk(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect, egui::Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    let text = t.galley.text().trim().to_string();
                    for r in t.galley.rows.iter().filter(|r| !r.row.glyphs.is_empty()) {
                        let whole = r.rect_without_leading_space().translate(t.pos.to_vec2());
                        let shown = whole.intersect(clip);
                        if shown.is_positive() && t.opacity_factor > 0.05 && !text.is_empty() {
                            out.push((text.clone(), whole, shown));
                        }
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
                _ => {}
            }
        }
        let mut v = Vec::new();
        for s in &out.shapes {
            walk(&s.shape, s.clip_rect, &mut v);
        }
        v
    }

    /// No text runs past the pane, no two texts overlap (the code itself
    /// and its line numbers are left out: long lines are clipped, as in
    /// any editor).
    fn check(out: &egui::FullOutput, width: f32, state: &str, code: &[&str]) -> Vec<String> {
        // (CodeView draws a line a text: those of any tab are code. Code
        // scrolls sideways: what is shown of it stays inside the pane.)
        let is_code = |s: &str| code.iter().any(|c| c.trim() == s || c.lines().any(|l| l.trim() == s));
        let mut bad = Vec::new();
        for (s, _, shown) in texts(out).iter().filter(|(s, _, _)| is_code(s)) {
            if shown.right() > width + 0.5 || shown.left() < -0.5 {
                bad.push(format!("{state} @ {width}: code \"{s}\" shown past the pane ({:.0}..{:.0})", shown.left(), shown.right()));
            }
        }
        let t: Vec<_> = texts(out).into_iter().filter(|(s, _, _)| !is_code(s) && !s.starts_with("1\n")).collect();
        for (s, whole, _) in &t {
            if whole.left() < -0.5 || whole.right() > width + 0.5 {
                bad.push(format!("{state} @ {width}: \"{s}\" runs past the pane ({:.0}..{:.0})", whole.left(), whole.right()));
            }
        }
        for i in 0..t.len() {
            for j in i + 1..t.len() {
                let (a, b) = (t[i].2.shrink(1.5), t[j].2.shrink(1.5));
                if a.is_positive() && b.is_positive() && a.intersects(b) {
                    bad.push(format!("{state} @ {width}: \"{}\" overlaps \"{}\"", t[i].0, t[j].0));
                }
            }
        }
        bad
    }

    fn frame(ctx: &egui::Context, a: &mut Assembler, width: f32, time: &mut f64) -> (egui::FullOutput, f32) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width + 300.0, 760.0))),
            time: Some(*time),
            ..Default::default()
        };
        *time += 1.0 / 60.0;
        let mut used = 0.0;
        let mut out = ctx.run_ui(raw, |ui| {
            let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 760.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(pane).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_clip_rect(pane);
            let mut actions = Vec::new();
            let mut syms = crate::symbols::Symbols::default();
            a.ui(&mut child, &mut actions, &mut syms, false);
            used = child.min_rect().right();
        });
        out.textures_delta.clear();
        (out, used)
    }

    /// Many tabs (long names, one changed), the find bar, quick open,
    /// symbols and find in files, at narrow, middle and wide widths.
    #[test]
    fn responsive_tabs() {
        let d = temp("pane");
        let files = [
            "main.c",
            "kit_sprites_and_masks_long_name.asm",
            "demo1.asm",
            "demo2.asm",
            "game.bas",
            "README.md",
            "sub/main.c",
            "levels.inc",
        ];
        std::fs::create_dir_all(d.join("sub")).unwrap();
        for f in files {
            std::fs::write(d.join(f), "int main(void) {\n  return 0;\n}\nloop: jr loop\n").unwrap();
        }
        let ctx = egui::Context::default();
        ctx.set_visuals(egui::Visuals::dark());
        crate::ui::style(&ctx);
        let mut a = Assembler::new(None, None);
        a.project_dir = Some(d.clone());
        for f in files {
            a.open_at(&d.join(f), 1).unwrap();
        }
        a.docs[3].append("; changed\n");
        // A line far wider than any pane (U7.1: scrolled, not wrapped).
        a.docs[3].append(&format!("    db {}0 ; the end\n", "1,".repeat(300)));
        a.activate(3);
        let code: Vec<String> = a.docs.iter().map(|x| x.text().to_string()).collect();
        let code: Vec<&str> = code.iter().map(String::as_str).collect();
        let mut time = 0.0;
        let mut bad = Vec::new();
        for w in [320.0, 560.0, 1200.0] {
            let mut shot = |a: &mut Assembler, state: &str| {
                for _ in 0..3 {
                    frame(&ctx, a, w, &mut time);
                }
                let (out, used) = frame(&ctx, a, w, &mut time);
                bad.extend(check(&out, w, state, &code));
                if used > w + 0.5 {
                    bad.push(format!("{state} @ {w}: the widgets reach {used:.0}, past the pane"));
                }
                let t = texts(&out);
                assert!(t.iter().any(|x| x.0 == "demo1.asm ●"), "{state} @ {w}: the changed tab shows ●");
                assert!(t.iter().any(|x| x.0 == "main.c — sub"), "{state} @ {w}: same names get their folder");
            };
            shot(&mut a, "tabs");
            a.open_find();
            shot(&mut a, "find bar");
            a.quick_open();
            a.quick.as_mut().unwrap().query = "main".into();
            shot(&mut a, "quick open");
            a.quick = None;
            a.goto_symbol();
            shot(&mut a, "symbols");
            a.symbol_pick = None;
            a.open_find_in_files();
            a.fif.query = "return".into();
            shot(&mut a, "find in files");
            // U7.1: replace in the file, and across files with the preview.
            a.fif.replace = Some("yield".into());
            shot(&mut a, "replace in files");
            assert!(!a.fif.preview.is_empty(), "@ {w}: the preview lists the files");
            a.fif.replace = None;
            a.fif.open = false;
            a.open_replace();
            a.doc_mut().unwrap().find.query = "loop".into();
            a.doc_mut().unwrap().find.opts.regex = true;
            shot(&mut a, "replace bar");
            a.doc_mut().unwrap().find.replace = None;
            a.doc_mut().unwrap().find.opts.regex = false;
            a.doc_mut().unwrap().find.open = false;
        }
        assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n"));
        let _ = std::fs::remove_dir_all(&d);
    }

    // ---- U7.1: on the CodeView ----

    /// Find and replace in the file: options, replace one, replace all as
    /// one undo step, a wrong pattern says so.
    #[test]
    fn replace_in_the_file() {
        let mut a = Assembler::empty();
        a.new_tab();
        let d = a.doc_mut().unwrap();
        d.set_text("ld a,1\nLD b,2\nload: ld c,a\n");
        d.find.query = "ld".into();
        d.find.opts.word = true;
        assert_eq!(d.find_count(), "3 found");
        d.find.opts.case = true;
        assert_eq!(d.find_count(), "2 found");
        d.find.replace = Some("LD".into());
        d.find_step(true);
        d.code.select_offsets(d.select.unwrap().0, d.select.unwrap().1);
        d.replace_one();
        assert_eq!(d.text(), "LD a,1\nLD b,2\nload: ld c,a\n");
        assert_eq!(d.replace_all(), 1);
        assert_eq!(d.text(), "LD a,1\nLD b,2\nload: LD c,a\n");
        d.find.opts = FindOpts { regex: true, ..FindOpts::default() };
        d.find.query = r"LD (\w),(\w+)".into();
        d.find.replace = Some("ld $2,$1".into());
        assert_eq!(d.replace_all(), 3);
        assert_eq!(d.text(), "ld 1,a\nld 2,b\nload: ld a,c\n");
        assert!(d.code.undo(), "replace all is one step");
        assert_eq!(d.text(), "LD a,1\nLD b,2\nload: LD c,a\n");
        d.find.query = "(".into();
        assert!(d.find_count().starts_with('✖'), "a wrong pattern: {}", d.find_count());
    }

    /// Replace across files: the preview lists every change; unticked files
    /// and changes are left; the changes go into the files' tabs (opened
    /// when not open, unsaved, the files on disk untouched); Undo takes
    /// them back in every tab.
    #[test]
    fn replace_across_files_preview() {
        let d = temp("replace");
        std::fs::write(d.join("a.asm"), "ld a,1\nld b,1\n").unwrap();
        std::fs::write(d.join("b.asm"), "ld c,1\n").unwrap();
        std::fs::write(d.join("c.asm"), "ld d,1\n").unwrap();
        let mut a = Assembler::empty();
        a.project_dir = Some(d.clone());
        a.open_at(&d.join("a.asm"), 1).unwrap();
        a.doc_mut().unwrap().append("ld e,1\n");
        a.fif.query = ",1".into();
        a.fif.replace = Some(",2".into());
        a.search();
        let files: Vec<String> = a.fif.preview.iter().map(|f| file_name(&f.path)).collect();
        assert_eq!(files, ["a.asm", "b.asm", "c.asm"]);
        assert_eq!(a.fif.preview[0].changes.len(), 3, "the tab's unsaved text is searched");
        assert_eq!((a.fif.preview[0].changes[1].line, a.fif.preview[0].changes[1].old.as_str(), a.fif.preview[0].changes[1].new.as_str()), (2, ",1", ",2"));
        // c.asm not at all, a.asm's second change not.
        a.fif.preview[2].changes.iter_mut().for_each(|c| c.on = false);
        a.fif.preview[0].changes[1].on = false;
        let front = a.doc().unwrap().id;
        assert_eq!(a.replace_in_files(), (3, 2));
        assert_eq!(a.doc().unwrap().id, front, "the tab in front stays");
        let text = |a: &Assembler, n: &str| a.docs[a.find_doc(&d.join(n)).unwrap()].text().to_string();
        assert_eq!(text(&a, "a.asm"), "ld a,2\nld b,1\nld e,2\n");
        assert_eq!(text(&a, "b.asm"), "ld c,2\n", "opened in a tab");
        assert!(a.find_doc(&d.join("c.asm")).is_none());
        assert!(a.docs.iter().all(Doc::dirty), "unsaved");
        assert_eq!(std::fs::read_to_string(d.join("b.asm")).unwrap(), "ld c,1\n", "files are only written by Save");
        assert_eq!(a.undo_replace(), 2);
        assert_eq!(text(&a, "a.asm"), "ld a,1\nld b,1\nld e,1\n");
        assert_eq!(text(&a, "b.asm"), "ld c,1\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Unsaved text is autosaved 30 s after it changes (and again every
    /// 30 s while it keeps changing), not while nothing changes.
    #[test]
    fn autosave_timing() {
        let mut a = Assembler::empty();
        a.new_tab();
        assert!(!a.autosave_due(0.0), "nothing unsaved");
        assert!(!a.autosave_due(100.0));
        a.doc_mut().unwrap().set_text("work\n");
        assert!(!a.autosave_due(110.0));
        assert!(!a.autosave_due(129.0));
        assert!(a.autosave_due(130.5), "30 s after the change");
        assert!(!a.autosave_due(170.0), "not again without a change");
        a.doc_mut().unwrap().append("more\n");
        assert!(!a.autosave_due(171.0));
        assert!(a.autosave_due(200.5));
        // Typing on and on: every 30 s.
        let mut saves = 0;
        for k in 0..120 {
            a.doc_mut().unwrap().append("x");
            saves += a.autosave_due(300.0 + k as f64) as usize;
        }
        assert_eq!(saves, 4);
        // Saved: nothing to autosave.
        let p = temp("autosave").join("f.asm");
        a.doc_mut().unwrap().save_to(p.clone());
        assert!(a.autosave_due(1000.0), "once, so the session drops the autosave file");
        assert!(!a.autosave_due(2000.0) && !a.autosave_due(3000.0));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    /// Dragging a tab to another place: the order is the session's.
    #[test]
    fn tab_reorder_persists() {
        let d = temp("reorder");
        let data = d.join("data");
        std::fs::create_dir_all(&data).unwrap();
        for f in ["a.asm", "b.asm", "c.asm"] {
            std::fs::write(d.join(f), "nop\n").unwrap();
        }
        let mut a = Assembler::empty();
        for f in ["a.asm", "b.asm", "c.asm"] {
            a.open_at(&d.join(f), 1).unwrap();
        }
        a.activate(1);
        a.move_tab(0, 2);
        let names: Vec<String> = a.docs.iter().map(Doc::name).collect();
        assert_eq!(names, ["b.asm", "c.asm", "a.asm"]);
        assert_eq!(a.doc().unwrap().name(), "b.asm", "the tab in front stays in front");
        let cfg = a.session(&data);
        let cfg: EditorCfg = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        let b = Assembler::restore(&cfg, &data);
        let names: Vec<String> = b.docs.iter().map(Doc::name).collect();
        assert_eq!(names, ["b.asm", "c.asm", "a.asm"]);
        assert_eq!(b.doc().unwrap().name(), "b.asm");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Typing goes into the CodeView through egui's events; undo is the
    /// tab's own (each tab keeps its own history).
    #[test]
    fn typing_and_undo_per_tab() {
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let mut a = Assembler::empty();
        a.new_tab();
        a.new_tab();
        let mut time = 0.0;
        let run = |a: &mut Assembler, events: Vec<egui::Event>, time: &mut f64| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                time: Some(*time),
                events,
                ..Default::default()
            };
            *time += 1.0 / 60.0;
            let mut out = ctx.run_ui(raw, |ui| {
                let mut actions = Vec::new();
                let mut syms = crate::symbols::Symbols::default();
                a.ui(ui, &mut actions, &mut syms, false);
            });
            out.textures_delta.clear();
        };
        a.doc_mut().unwrap().jump_to = Some(1);
        run(&mut a, Vec::new(), &mut time);
        run(&mut a, vec![egui::Event::Text("nop".into())], &mut time);
        assert_eq!(a.text(), "nop");
        a.activate(0);
        a.doc_mut().unwrap().jump_to = Some(1);
        run(&mut a, Vec::new(), &mut time);
        run(&mut a, vec![egui::Event::Text("halt".into())], &mut time);
        assert_eq!(a.text(), "halt");
        let z = egui::Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
        run(&mut a, vec![z.clone()], &mut time);
        assert_eq!(a.text(), "");
        a.activate(1);
        assert_eq!(a.text(), "nop", "the other tab's text and undo are its own");
        assert!(a.docs[1].code.history.can_undo());
    }

    // ---- U7.2: split views, folds and the minimap in the Editor ----

    fn run72(ctx: &egui::Context, a: &mut Assembler, size: egui::Vec2, events: Vec<egui::Event>, time: &mut f64) -> egui::FullOutput {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), time: Some(*time), events, ..Default::default() };
        *time += 1.0 / 60.0;
        let mut out = ctx.run_ui(raw, |ui| {
            let mut actions = Vec::new();
            let mut syms = crate::symbols::Symbols::default();
            a.ui(ui, &mut actions, &mut syms, false);
        });
        out.textures_delta.clear();
        out
    }

    /// One file split in two: one text and undo, each view its own caret
    /// and scroll; typing in either shows in both; a click in the other
    /// view brings it to the front; Ctrl+\ again: one view.
    #[test]
    fn split_same_file_edits_show_in_both() {
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let mut a = Assembler::empty();
        a.new_tab();
        a.doc_mut().unwrap().set_text("start:\n    ld a,1\n    ret\n");
        a.toggle_split();
        let mut t = 0.0;
        let size = egui::vec2(1200.0, 600.0);
        a.focus_code = true;
        run72(&ctx, &mut a, size, Vec::new(), &mut t);
        let (ra, rb) = (a.view_rects[0], a.view_rects[1]);
        assert!(ra.is_positive() && rb.is_positive() && ra.right() <= rb.left(), "side by side: {ra:?} {rb:?}");
        // Type in the front view (the left one).
        a.docs[0].code.set_caret(Pos::new(2, 7));
        run72(&ctx, &mut a, size, vec![egui::Event::Text(" ; done".into())], &mut t);
        assert_eq!(a.text(), "start:\n    ld a,1\n    ret ; done\n");
        let out = run72(&ctx, &mut a, size, Vec::new(), &mut t);
        let shown = texts(&out).into_iter().filter(|x| x.0 == "ret ; done").count();
        assert_eq!(shown, 2, "both views show the edit");
        // Click in the right view: it comes to the front with its own caret.
        let p = egui::pos2(rb.left() + 120.0, rb.top() + 20.0 + 4.0 + 8.0);
        let ev = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        run72(&ctx, &mut a, size, vec![egui::Event::PointerMoved(p), ev(true)], &mut t);
        run72(&ctx, &mut a, size, vec![ev(false)], &mut t);
        let split = a.split.as_ref().unwrap();
        assert_eq!(split.front, 1, "the right view is in front");
        assert_eq!(a.docs[0].code.caret().line, 0, "its caret is where it was clicked");
        let left_caret = split.panes[0].view.as_ref().unwrap().cursors.primary().head;
        assert_eq!(left_caret.line, 2, "the left view keeps its own caret");
        // Typing there edits the one text; the left caret moves with it.
        run72(&ctx, &mut a, size, vec![egui::Event::Text("; ".into())], &mut t);
        assert!(a.text().starts_with("st; art:") || a.text().contains("; "), "{}", a.text());
        assert_eq!(a.split.as_ref().unwrap().panes[0].view.as_ref().unwrap().cursors.primary().head.line, 2);
        // One undo history: Ctrl+Z in the right view takes back its edit.
        let z = egui::Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
        run72(&ctx, &mut a, size, vec![z.clone()], &mut t);
        assert_eq!(a.text(), "start:\n    ld a,1\n    ret ; done\n");
        // Another tab dropped on the left side shows there.
        a.new_tab();
        a.doc_mut().unwrap().set_text("other\n");
        a.activate(0);
        run72(&ctx, &mut a, size, Vec::new(), &mut t);
        let ra = a.view_rects[0];
        a.drop_tab(1, ra.center());
        assert_eq!(a.split.as_ref().map(|s| s.panes[0].tab), Some(a.docs[1].id));
        let out = run72(&ctx, &mut a, size, Vec::new(), &mut t);
        assert!(texts(&out).iter().any(|x| x.0 == "other"), "the other tab is shown");
        assert!(texts(&out).iter().any(|x| x.0 == "ret ; done"), "and the front one");
        a.toggle_split();
        assert!(a.split.is_none());
    }

    /// A tab dragged from the strip onto the far half of the Editor: a
    /// split shows it there; dragged onto the front side: it comes to the
    /// front.
    #[test]
    fn tab_dragged_onto_a_side() {
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let mut a = Assembler::empty();
        a.new_tab();
        a.doc_mut().unwrap().set_text("first\n");
        a.new_tab();
        a.doc_mut().unwrap().set_text("second\n");
        a.activate(0);
        let mut t = 0.0;
        let size = egui::vec2(1200.0, 600.0);
        let out = run72(&ctx, &mut a, size, Vec::new(), &mut t);
        let all: Vec<String> = texts(&out).into_iter().map(|x| x.0).collect();
        let tab = texts(&out).into_iter().find(|x| x.0.contains("Untitled 2")).unwrap_or_else(|| panic!("the tab in {all:?}")).1.center();
        let drag = |a: &mut Assembler, t: &mut f64, to: egui::Pos2| {
            let ev = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            run72(&ctx, a, size, vec![egui::Event::PointerMoved(tab), ev(tab, true)], t);
            for i in 1..=10 {
                run72(&ctx, a, size, vec![egui::Event::PointerMoved(tab + (to - tab) * (i as f32 / 10.0))], t);
            }
            run72(&ctx, a, size, vec![ev(to, false)], t);
            run72(&ctx, a, size, Vec::new(), t);
        };
        let r = a.editor_rect;
        drag(&mut a, &mut t, egui::pos2(r.right() - 100.0, r.center().y));
        let s = a.split.as_ref().expect("a split");
        assert_eq!((s.panes[1].tab, a.active), (a.docs[1].id, 0), "the dragged tab on the right, the front one on the left");
        let out = run72(&ctx, &mut a, size, Vec::new(), &mut t);
        assert!(texts(&out).iter().any(|x| x.0 == "second") && texts(&out).iter().any(|x| x.0 == "first"));
        // Onto the front (left) side: it comes to the front there.
        let ra = a.view_rects[0];
        drag(&mut a, &mut t, ra.center());
        assert_eq!(a.active, 1, "the tab in front is the dragged one");
    }

    /// The split's invariant (U7.4): each tab shown has exactly one view
    /// with the tab's own state, and the view in front is it.
    fn owners_ok(a: &Assembler) -> bool {
        let Some(s) = &a.split else { return true };
        let front_owner = s.panes[s.front].view.is_none() && s.panes[s.front].tab == a.docs[a.active].id;
        front_owner && s.panes.iter().all(|p| s.panes.iter().filter(|q| q.tab == p.tab && q.view.is_none()).count() == 1)
    }

    /// U7.4 (4): four views in a 2x2 grid; the divider dragged resizes
    /// them; a tab dropped on a view shows there; the keys move between
    /// views (Ctrl+1..4, a click); an edit shows in every view of its
    /// tab; closing a view; the views come back with the session.
    #[test]
    fn four_views_grid_divider_focus() {
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let d = temp("views74");
        let data = d.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(d.join("a.asm"), "start:\n    ld a,1\n    ret\n").unwrap();
        std::fs::write(d.join("b.c"), "int b;\n").unwrap();
        let mut a = Assembler::empty();
        a.open_at(&d.join("a.asm"), 1).unwrap();
        a.open_at(&d.join("b.c"), 1).unwrap();
        a.activate(0);
        for _ in 0..3 {
            a.add_view();
        }
        a.add_view();
        let s = a.split.as_ref().unwrap();
        assert_eq!((s.panes.len(), s.layout), (4, SplitLayout::Grid), "four at most, a grid");
        assert!(owners_ok(&a));
        let mut t = 0.0;
        let size = egui::vec2(1200.0, 700.0);
        a.focus_code = true;
        run72(&ctx, &mut a, size, Vec::new(), &mut t);
        let r = a.view_rects.clone();
        assert_eq!(r.len(), 4);
        assert!(r[0].right() < r[1].left() && r[2].right() < r[3].left() && r[0].bottom() < r[2].top() && r[1].bottom() < r[3].top(), "2x2: {r:?}");
        // Drag the vertical divider 150 px to the right.
        let p0 = egui::pos2((r[0].right() + r[1].left()) / 2.0, r[0].center().y);
        let btn = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        run72(&ctx, &mut a, size, vec![egui::Event::PointerMoved(p0)], &mut t);
        run72(&ctx, &mut a, size, vec![btn(p0, true)], &mut t);
        for i in 1..=10 {
            run72(&ctx, &mut a, size, vec![egui::Event::PointerMoved(p0 + egui::vec2(15.0 * i as f32, 0.0))], &mut t);
        }
        run72(&ctx, &mut a, size, vec![btn(p0 + egui::vec2(150.0, 0.0), false)], &mut t);
        run72(&ctx, &mut a, size, Vec::new(), &mut t);
        let r2 = a.view_rects.clone();
        assert!((r2[0].width() - r[0].width() - 150.0).abs() < 4.0, "the left views grew by 150 px: {} -> {}", r[0].width(), r2[0].width());
        assert!((r2[2].width() - r2[0].width()).abs() < 1.0, "the grid's columns stay aligned");
        // A tab dropped on view 3 shows there.
        a.drop_tab(1, r2[2].center());
        assert_eq!(a.split.as_ref().unwrap().panes[2].tab, a.docs[1].id);
        assert!(owners_ok(&a));
        // Ctrl+4: view 4 gets the keys (its tab in front, its own state).
        a.focus_view(3);
        run72(&ctx, &mut a, size, Vec::new(), &mut t);
        assert_eq!(a.split.as_ref().unwrap().front, 3);
        assert!(owners_ok(&a));
        assert!(ctx.memory(|m| m.has_focus(a.docs[a.active].edit_id())), "the keys are in view 4");
        // Typing there shows in the three views of a.asm.
        a.docs[0].code.set_caret(Pos::new(2, 7));
        run72(&ctx, &mut a, size, vec![egui::Event::Text(" ; x".into())], &mut t);
        let out = run72(&ctx, &mut a, size, Vec::new(), &mut t);
        assert_eq!(texts(&out).into_iter().filter(|x| x.0 == "ret ; x").count(), 3, "every view of a.asm shows the edit");
        // Ctrl+3: view 3 (b.c) in front.
        a.focus_view(2);
        run72(&ctx, &mut a, size, Vec::new(), &mut t);
        assert_eq!(a.active, 1);
        assert!(owners_ok(&a));
        // Word wrap for b.c (the tab in front), kept with the session.
        a.toggle_wrap();
        assert!(a.docs[1].wrap && !a.docs[0].wrap);
        // The session keeps the four views, the layout and the divider.
        let cfg = a.session(&data);
        let cfg: EditorCfg = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        let b = Assembler::restore(&cfg, &data);
        let (sa, sb) = (a.split.as_ref().unwrap(), b.split.as_ref().expect("the views are back"));
        assert_eq!((sb.panes.len(), sb.front, sb.layout), (4, 2, SplitLayout::Grid));
        assert_eq!(sb.panes.iter().map(|p| b.index_of(p.tab)).collect::<Vec<_>>(), sa.panes.iter().map(|p| a.index_of(p.tab)).collect::<Vec<_>>());
        assert!((sb.xs[0] - sa.xs[0]).abs() < 1e-6);
        assert!(b.docs[1].wrap && !b.docs[0].wrap, "word wrap per tab");
        assert!(owners_ok(&b));
        // Closing views: three, then two, then one (no split).
        a.close_view(0);
        assert_eq!(a.split.as_ref().unwrap().panes.len(), 3);
        assert!(owners_ok(&a));
        a.close_view(0);
        assert!(owners_ok(&a));
        a.close_view(0);
        assert!(a.split.is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Folds and the split come back with the session (each tab's folded
    /// lines; the split's other tab, its layout and its own folds).
    #[test]
    fn session_keeps_folds_and_split() {
        let d = temp("session72");
        let data = d.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(d.join("game.asm"), "a:\n  nop\n  nop\nb:\n  ret\n  ret\nc:\n  ret\n").unwrap();
        std::fs::write(d.join("main.c"), "int f(void)\n{\n  return 1;\n}\n").unwrap();
        let mut a = Assembler::empty();
        a.open_at(&d.join("game.asm"), 1).unwrap();
        assert!(a.doc_mut().unwrap().code.toggle_fold(3));
        a.open_at(&d.join("main.c"), 1).unwrap();
        assert!(a.doc_mut().unwrap().code.toggle_fold(1));
        a.activate(0);
        a.toggle_split();
        // The split's own view of game.asm: a: folded there, not in front.
        {
            let split = a.split.as_mut().unwrap();
            let v = split.panes[1].view.as_mut().unwrap();
            a.docs[0].code.swap_view(v);
            a.docs[0].code.unfold_all();
            assert!(a.docs[0].code.toggle_fold(0));
            a.docs[0].code.swap_view(v);
            // The tab in front on the second side, top and bottom.
            split.panes.swap(0, 1);
            split.front = 1;
            split.layout = SplitLayout::Column;
        }
        a.minimap = false;
        let cfg = a.session(&data);
        assert_eq!(cfg.tabs[0].folds, vec![3]);
        assert_eq!(cfg.tabs[1].folds, vec![1]);
        let cfg: EditorCfg = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        let b = Assembler::restore(&cfg, &data);
        assert_eq!(b.docs[0].code.folds.starts(), vec![3]);
        assert_eq!(b.docs[1].code.folds.starts(), vec![1]);
        let s = b.split.as_ref().expect("the split is back");
        assert_eq!((s.panes[0].tab, s.front, s.layout), (b.docs[0].id, 1, SplitLayout::Column));
        assert_eq!(s.panes[0].view.as_ref().unwrap().folds.starts(), vec![0], "the other view's own folds");
        assert!(!b.minimap, "the minimap setting");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The Editor split (same file, and two files), with folds and the
    /// minimap, at 320, 560 and 1200 px: nothing runs past the pane or
    /// overlaps; narrow panes stack the views; the minimap only where
    /// there is room.
    #[test]
    fn responsive_split_folds_minimap() {
        let d = temp("pane72");
        std::fs::create_dir_all(&d).unwrap();
        let asm = "; a game\nmain:\n    ld a,1\n    call draw\n    ret\ndraw:\n    ld hl,$4000\n    ld (hl),a\n    ret\n";
        std::fs::write(d.join("game.asm"), asm).unwrap();
        std::fs::write(d.join("main.c"), "int f(void)\n{\n  return 1;\n}\nint g(void)\n{\n  return 2;\n}\n").unwrap();
        let ctx = egui::Context::default();
        ctx.set_visuals(egui::Visuals::dark());
        crate::ui::style(&ctx);
        let mut a = Assembler::new(None, None);
        a.project_dir = Some(d.clone());
        a.open_at(&d.join("main.c"), 1).unwrap();
        a.doc_mut().unwrap().code.toggle_fold(1);
        a.open_at(&d.join("game.asm"), 1).unwrap();
        a.doc_mut().unwrap().code.toggle_fold(5);
        let code: Vec<String> = a.docs.iter().map(|x| x.text().to_string()).collect();
        let code: Vec<&str> = code.iter().map(String::as_str).collect();
        let mut time = 0.0;
        let mut bad = Vec::new();
        for w in [320.0, 560.0, 1200.0] {
            for two in [false, true] {
                a.split = None;
                a.activate(2);
                a.toggle_split();
                if two {
                    let s = a.split.as_mut().unwrap();
                    s.panes[1].tab = a.docs[1].id;
                    s.panes[1].view = None;
                }
                let state = if two { "split of two files" } else { "split of one file" };
                for _ in 0..3 {
                    frame(&ctx, &mut a, w, &mut time);
                }
                let (out, used) = frame(&ctx, &mut a, w, &mut time);
                bad.extend(check(&out, w, state, &code));
                if used > w + 0.5 {
                    bad.push(format!("{state} @ {w}: the widgets reach {used:.0}, past the pane"));
                }
                let (ra, rb) = (a.view_rects[0], a.view_rects[1]);
                if ra.intersects(rb) {
                    bad.push(format!("{state} @ {w}: the views overlap"));
                }
                let stacked = rb.top() >= ra.bottom();
                if (w < SPLIT_STACK_W) != stacked {
                    bad.push(format!("{state} @ {w}: stacked {stacked}"));
                }
                let t = texts(&out);
                if !t.iter().any(|x| x.0.starts_with("… 3 lines")) {
                    bad.push(format!("{state} @ {w}: the folded draw: block is not shown"));
                }
                // The minimap: in views at least 500 px wide only (its mesh).
                let meshes = out.shapes.iter().filter(|c| matches!(&c.shape, egui::Shape::Mesh(m) if !m.vertices.is_empty() && m.texture_id == egui::TextureId::default())).count();
                let wide = ra.width() >= MINIMAP_MIN_W;
                if wide && meshes == 0 {
                    bad.push(format!("{state} @ {w}: no minimap in a {:.0} px view", ra.width()));
                }
            }
        }
        assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
