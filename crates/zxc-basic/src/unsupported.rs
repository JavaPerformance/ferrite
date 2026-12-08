//! Features of later milestones: each is an error with a code, the
//! feature's name, the milestone that adds it and the fallback note
//! (DESIGN.md section 1: "Unsupported features are errors, never
//! silent").

use crate::lex::Kw;
use crate::{Diagnostic, Severity};

/// One unsupported feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Feature {
    /// Key used by the parser and checker.
    pub key: &'static str,
    pub code: &'static str,
    /// What it is, for the message.
    pub what: &'static str,
    /// `M6`, `M8`, or empty for "not planned".
    pub milestone: &'static str,
    /// Why / what the milestone is.
    pub note: &'static str,
}

pub const FEATURES: &[Feature] = &[
    Feature { key: "float", code: "B0101", what: "the Float type", milestone: "M6", note: "BASIC B2, ROM floating point" },
    Feature { key: "fixed", code: "B0102", what: "the Fixed (16.16) type", milestone: "M6", note: "BASIC B2" },
    Feature { key: "math", code: "B0103", what: "this maths function", milestone: "M6", note: "BASIC B2, Float" },
    Feature { key: "graphics", code: "B0104", what: "PLOT/DRAW/CIRCLE/POINT/ATTR/SCREEN$", milestone: "M6", note: "BASIC B2, graphics" },
    Feature { key: "data", code: "B0105", what: "DATA/READ/RESTORE", milestone: "M6", note: "BASIC B2" },
    Feature { key: "on", code: "B0106", what: "ON ... GOTO/GOSUB", milestone: "M6", note: "BASIC B2" },
    Feature { key: "module", code: "B0107", what: "MODULE", milestone: "M8", note: "128K banking" },
    Feature { key: "type", code: "B0108", what: "TYPE records", milestone: "M6", note: "BASIC B2" },
    Feature { key: "dim dynamic", code: "B0109", what: "DIM DYNAMIC/REDIM/ERASE", milestone: "M6", note: "BASIC B2, dynamic arrays" },
    Feature { key: "bounds", code: "B0110", what: "LBOUND/UBOUND", milestone: "M6", note: "BASIC B2" },
    Feature { key: "tape", code: "B0112", what: "LOAD/SAVE/VERIFY", milestone: "M6", note: "BASIC B2" },
    Feature { key: "input", code: "B0113", what: "INPUT", milestone: "M6", note: "BASIC B2" },
    Feature { key: "library", code: "B0114", what: "this library include", milestone: "M6", note: "BASIC B2 library includes, Ferrite's own implementations" },
    Feature { key: "bold", code: "B0116", what: "BOLD/ITALIC", milestone: "M6", note: "BASIC B2" },
    Feature { key: "use", code: "B0117", what: "USE/FROM", milestone: "M8", note: "BASIC 2.0 modules" },
    Feature { key: "andalso", code: "B0118", what: "ANDALSO/ORELSE", milestone: "M8", note: "BASIC 2.0" },
    Feature { key: "constructor", code: "B0119", what: "CONSTRUCTOR", milestone: "M8", note: "BASIC 2.0" },
    Feature { key: "printer", code: "B0120", what: "LPRINT/LLIST/COPY", milestone: "", note: "the ZX Printer" },
    Feature { key: "optional", code: "B0124", what: "an optional parameter", milestone: "M6", note: "BASIC B2" },
    Feature { key: "rnd", code: "B0123", what: "RND outside `RND * n` scaled to an integer", milestone: "M6", note: "RND is a Float" },
    Feature { key: "gosub in sub", code: "B0122", what: "GOSUB inside a SUB or FUNCTION", milestone: "M6", note: "BASIC B2" },
    Feature { key: "array param", code: "B0125", what: "an array parameter", milestone: "M6", note: "BASIC B2" },
    Feature { key: "sinclair", code: "B0115", what: "--sinclair mode", milestone: "M6", note: "BASIC B2" },
];

/// zxc extensions: what zxbc 1.19 has no equivalent for (`zxc check
/// --compat` lists them; a program using one does not build with zxbc).
pub const EXTENSIONS: &[(&str, &str, &str)] = &[
    ("type", "Z0101", "TYPE records (documented Boriel, but not built by the pinned zxbc 1.19.0: \"Unexpected token 'AS'\")"),
    ("ptr", "Z0102", "a TYPE PTR (a record's address, its fields read through it)"),
    ("extern", "Z0103", "DECLARE EXTERN (a variable of assembler code)"),
    ("contract", "Z0104", "DECLARE ... CONTRACT (a routine called in the registers its contract names)"),
    ("text arg", "Z0105", "a String passed as an address (its characters' address)"),
    ("gosub sub", "Z0106", "GOSUB inside a SUB or FUNCTION (zxbc: \"GOSUB not allowed within SUB or FUNCTION\")"),
    ("dynamic array", "Z0107", "an array with bounds known only at run time, REDIM or ERASE (zxbc 1.19: \"Array bounds must be constants\")"),
    ("printer", "Z0108", "LPRINT, LLIST or COPY (the ZX Printer through the ROM; zxbc 1.19 has none)"),
    ("omitted out", "Z0109", "a Kit routine's extra output left out (the output is not stored)"),
    ("array addr", "Z0110", "an array's name passed as an address (its first element's)"),
    ("extern use", "Z0111", "a variable of assembler code (DECLARE EXTERN, such as the Kit's kit_spr table)"),
    ("record", "Z0112", "a record's field (TYPE, PTR)"),
];

/// The code of `check --compat`'s one line for a generated file (kit.bas,
/// asm.bas): the extensions in it, counted.
pub const GENERATED_CODE: &str = "Z0100";

/// What an extension's code is, in a few words (the counts of a
/// generated file).
pub fn extension_short(code: &str) -> &'static str {
    match code {
        "Z0101" => "TYPE",
        "Z0102" => "TYPE PTR",
        "Z0103" => "DECLARE EXTERN",
        "Z0104" => "DECLARE ... CONTRACT",
        _ => EXTENSIONS.iter().find(|e| e.1 == code).map_or("other", |e| e.0),
    }
}

/// The note for zxc extension `key` at a place.
pub fn extension(key: &str, file: &str, line: u32, col: u32) -> Diagnostic {
    let (_, code, what) = EXTENSIONS.iter().find(|e| e.0 == key).copied().unwrap_or(EXTENSIONS[0]);
    let mut d = Diagnostic::new(file, line, col, Severity::Warning, format!("{what} is a zxc extension: zxbc does not build this"));
    d.code = Some(code);
    d
}

pub fn feature(key: &str) -> &'static Feature {
    FEATURES.iter().find(|f| f.key == key).unwrap_or(&FEATURES[0])
}

/// The diagnostic for feature `key` at a place.
pub fn diag(key: &str, file: &str, line: u32, col: u32, detail: Option<&str>) -> Diagnostic {
    let f = feature(key);
    let what = detail.map_or(f.what.to_string(), |d| d.to_string());
    let msg = if f.milestone.is_empty() {
        format!("{what} is not supported ({})", f.note)
    } else {
        format!("{what} is not supported yet (planned: {}, {})", f.milestone, f.note)
    };
    let mut d = Diagnostic::new(file, line, col, Severity::Error, msg);
    d.code = Some(f.code);
    d.notes.push("to build this program with an installed zxbc instead, set fallback = \"zxbc\" in [basic]".into());
    d
}

/// Keywords that start a statement of a later milestone.
pub fn statement_key(k: Kw) -> Option<&'static str> {
    Some(match k {
        Kw::Load | Kw::Save | Kw::Verify => "tape",
        Kw::Type => "type",
        Kw::Redim | Kw::Erase => "dim dynamic",
        Kw::Module => "module",
        Kw::Use | Kw::From => "use",
        Kw::Constructor => "constructor",
        Kw::Lprint | Kw::Llist | Kw::Copy => "printer",
        _ => return None,
    })
}

/// Keywords that are expressions of a later milestone.
pub fn expr_keyword_key(k: Kw) -> Option<&'static str> {
    Some(match k {
        Kw::AndAlso | Kw::OrElse => "andalso",
        Kw::Float => "float",
        Kw::Fixed => "fixed",
        _ => return None,
    })
}

/// Built-in functions of a later milestone (case-insensitive names).
pub fn function_key(name: &str) -> Option<&'static str> {
    let u = name.to_ascii_uppercase();
    Some(match u.as_str() {
        "SIN" | "COS" | "TAN" | "ASN" | "ACS" | "ATN" | "LN" | "EXP" | "SQR" | "VAL" | "INT" | "ABS" | "SGN" | "PI" => "math",
        _ => return None,
    })
}

/// Is `name` a documented library include that is not provided yet?
pub fn library_include(name: &str) -> Option<&'static str> {
    const B2: &[&str] = &[
        "keys.bas", "string.bas", "print42.bas", "print64.bas", "hex.bas", "attr.bas", "point.bas", "screen.bas",
        "pos.bas", "csrlin.bas", "input.bas", "putchars.bas", "scroll.bas", "memcopy.bas", "fastplot.bas",
        "winscroll.bas", "sinclair.bas", "random.bas", "alloc.bas", "basic.bas", "lcase.bas", "ucase.bas",
        "puttile.bas",
    ];
    B2.iter().copied().find(|n| n.eq_ignore_ascii_case(name))
}
