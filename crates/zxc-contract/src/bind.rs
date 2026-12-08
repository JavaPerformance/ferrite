//! Bindings generated from `;@` declarations: record layouts
//! (`;@ struct` / `;@ field`), the C header (`kit.h`, `asm.h`) and the
//! BASIC declarations (`kit.bas`, `asm.bas`).
//!
//! * A routine becomes a prototype whose `__contract` is the routine's
//!   contract, so a call loads the registers it names and calls the
//!   routine itself: no wrapper.
//! * The first output is the return value; further outputs are pointer
//!   parameters after the inputs (pass `NULL` for the ones not wanted).
//! * `;@ var` becomes an `extern` (its symbol `_kit_frames` is an alias the
//!   driver defines: [`Bindings::aliases`]), `;@ const` and `;@ config` a
//!   `#define` with the value, `;@ struct` a `typedef struct`.
//! * Kit names get the `kit_` prefix (`KIT_` for constants), except names
//!   that already have it; a project's own asm keeps its names.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::eval;
use crate::{CType, Contract, Declarations, Loc, Param, StructDecl};

/// A record laid out: offsets and sizes in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub name: String,
    pub size: u16,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: CType,
    pub offset: u16,
    pub size: u16,
    /// `readonly [by ROUTINE]`: the Kit maintains it.
    pub readonly: bool,
    pub by: Option<String>,
    pub volatile: bool,
}

impl Record {
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}

/// The size of a field or variable type (records from `records`).
pub fn type_size(ty: &CType, records: &[Record], value: &dyn Fn(&str) -> Option<i64>) -> Result<u16, String> {
    Ok(match ty {
        CType::Struct(n) => records.iter().find(|r| &r.name == n).map(|r| r.size).ok_or_else(|| format!("unknown record type '{n}'"))?,
        CType::Array(t, n) => {
            let len = array_len(n, value)?;
            let e = type_size(t, records, value)?;
            u16::try_from(e as u32 * len as u32).map_err(|_| format!("{ty} is larger than 64K"))?
        }
        t => t.bytes() as u16,
    })
}

/// The length of `T[N]` (`T[]` is 0: an open-ended table).
pub fn array_len(n: &str, value: &dyn Fn(&str) -> Option<i64>) -> Result<u16, String> {
    if n.is_empty() {
        return Ok(0);
    }
    let v = eval::eval(n, value)?;
    u16::try_from(v).map_err(|_| format!("array length {n} = {v} is out of range"))
}

/// Lay out the records (a record may contain records declared anywhere in
/// the list). Errors name the struct's or field's line.
pub fn records(structs: &[StructDecl], value: &dyn Fn(&str) -> Option<i64>) -> (Vec<Record>, Vec<(usize, String)>) {
    let mut done: Vec<Record> = Vec::new();
    let mut errors = Vec::new();
    let mut pending: Vec<&StructDecl> = structs.iter().collect();
    // Records using other records: lay out in dependency order.
    while !pending.is_empty() {
        let before = pending.len();
        let mut rest = Vec::new();
        for s in pending {
            let deps_ready = s.fields.iter().all(|f| {
                let mut t = &f.ty;
                while let CType::Array(e, _) = t {
                    t = e;
                }
                match t {
                    CType::Struct(n) => done.iter().any(|r| &r.name == n) || !structs.iter().any(|x| &x.name == n),
                    _ => true,
                }
            });
            if !deps_ready {
                rest.push(s);
                continue;
            }
            match layout(s, &done, value) {
                Ok(r) => done.push(r),
                Err(e) => {
                    errors.extend(e);
                    // Keep going with what can be laid out.
                    done.push(Record { name: s.name.clone(), size: 0, fields: Vec::new() });
                }
            }
        }
        if rest.len() == before {
            for s in &rest {
                errors.push((s.line, format!("struct {} contains itself", s.name)));
            }
            break;
        }
        pending = rest;
    }
    // Declaration order.
    done.sort_by_key(|r| structs.iter().position(|s| s.name == r.name));
    (done, errors)
}

fn layout(s: &StructDecl, done: &[Record], value: &dyn Fn(&str) -> Option<i64>) -> Result<Record, Vec<(usize, String)>> {
    let mut errors = Vec::new();
    let mut fields: Vec<Field> = Vec::new();
    let mut end = 0u32;
    for f in &s.fields {
        let size = match type_size(&f.ty, done, value) {
            Ok(n) => n,
            Err(e) => {
                errors.push((f.line, format!("{}.{}: {e}", s.name, f.name)));
                continue;
            }
        };
        let offset = match &f.offset {
            Some(o) => match eval::eval(o, value) {
                Ok(v) if (0..0x10000).contains(&v) => v as u32,
                Ok(v) => {
                    errors.push((f.line, format!("{}.{}: offset {o} = {v} is out of range", s.name, f.name)));
                    continue;
                }
                Err(e) => {
                    errors.push((f.line, format!("{}.{}: offset {o}: {e}", s.name, f.name)));
                    continue;
                }
            },
            None => end,
        };
        if let Some(p) = fields.iter().find(|p| offset < p.offset as u32 + p.size as u32 && p.offset as u32 <= offset) {
            errors.push((f.line, format!("{}.{} at {offset} overlaps {} ({}..{})", s.name, f.name, p.name, p.offset, p.offset + p.size)));
            continue;
        }
        if let Some(p) = fields.iter().find(|p| p.offset as u32 >= offset && (p.offset as u32) < offset + size as u32) {
            errors.push((f.line, format!("{}.{} ({offset}..{}) overlaps {} at {}", s.name, f.name, offset + size as u32, p.name, p.offset)));
            continue;
        }
        fields.push(Field { name: f.name.clone(), ty: f.ty.clone(), offset: offset as u16, size, readonly: f.readonly, by: f.by.clone(), volatile: f.volatile });
        end = end.max(offset + size as u32);
    }
    let size = match &s.size {
        Some(sz) => match eval::eval(sz, value) {
            Ok(v) if v as u32 >= end && v < 0x10000 => v as u32,
            Ok(v) => {
                errors.push((s.line, format!("struct {}: size {v} is smaller than its fields ({end} bytes)", s.name)));
                end
            }
            Err(e) => {
                errors.push((s.line, format!("struct {}: size {sz}: {e}", s.name)));
                end
            }
        },
        None => end,
    };
    fields.sort_by_key(|f| f.offset);
    if errors.is_empty() { Ok(Record { name: s.name.clone(), size: size as u16, fields }) } else { Err(errors) }
}

/// How names are written.
#[derive(Clone, Debug)]
pub struct Style {
    /// `kit_` for the Kit, empty for the project's own asm.
    pub prefix: String,
    /// The file being written (`kit.h`), for the banner and guard.
    pub file: String,
    /// Records declared elsewhere (the Kit's, for `asm.h`) and the
    /// prefix of their binding names (`kit_`): `;@ var
    /// gfx_walk:anim_step[]` in a game's asm is a `kit_anim_step` table.
    pub imported: Vec<Record>,
    pub imported_prefix: String,
}

impl Style {
    pub fn kit() -> Style {
        Style { prefix: "kit_".into(), file: "kit".into(), imported: Vec::new(), imported_prefix: String::new() }
    }

    pub fn asm() -> Style {
        Style { prefix: String::new(), file: "asm".into(), imported: Vec::new(), imported_prefix: String::new() }
    }

    /// The project's asm with the Kit's records in scope.
    pub fn asm_with_kit(records: &[Record]) -> Style {
        Style { imported: records.to_vec(), imported_prefix: "kit_".into(), ..Style::asm() }
    }

    /// The binding name of a routine, variable or record.
    pub fn name(&self, n: &str) -> String {
        if self.imported.iter().any(|r| r.name == n) && !n.starts_with(&self.imported_prefix) {
            return format!("{}{n}", self.imported_prefix);
        }
        if self.prefix.is_empty() || n.starts_with(&self.prefix) { n.to_string() } else { format!("{}{n}", self.prefix) }
    }

    /// The binding name of a constant.
    pub fn constant(&self, n: &str) -> String {
        let p = self.prefix.to_ascii_uppercase();
        if p.is_empty() || n.to_ascii_uppercase().starts_with(&p) { n.to_string() } else { format!("{p}{n}") }
    }
}

/// One source file's declarations.
pub struct Source<'a> {
    /// The path shown in comments (`kit/screen.asm`).
    pub file: &'a str,
    pub decls: &'a Declarations,
    /// The source text: the comment lines above a routine become its doc.
    pub text: &'a str,
}

/// The generated files.
#[derive(Clone, Debug, Default)]
pub struct Bindings {
    pub c: String,
    pub basic: String,
    /// `(symbol, target)`: EQUs the assembly needs so C externs reach the
    /// asm variables (`_kit_frames equ frames`).
    pub aliases: Vec<(String, String)>,
    /// Records laid out.
    pub records: Vec<Record>,
    /// Routines not callable from C or BASIC, and why.
    pub skipped: Vec<(String, String)>,
    /// Problems (file:line: message).
    pub errors: Vec<String>,
}

const C_KEYWORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for",
    "goto", "if", "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct",
    "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "bool", "true", "false", "NULL",
];

fn c_ident(n: &str) -> String {
    let n = n.replace('.', "_");
    if C_KEYWORDS.contains(&n.as_str()) { format!("{n}_") } else { n }
}

/// Why a contract cannot be called from compiled code, if it cannot.
pub fn callable(c: &Contract) -> Result<(), String> {
    for p in &c.inputs {
        match &p.loc {
            Loc::Reg8(r) if r.starts_with('I') => return Err(format!("input {} in {r}", p.name)),
            Loc::Aedcb => return Err(format!("input {} in AEDCB (ROM float order)", p.name)),
            _ => {}
        }
    }
    for p in &c.outputs {
        match &p.loc {
            Loc::Reg8(r) if r.starts_with('I') => return Err(format!("output {} in {r}", p.name)),
            Loc::Aedcb | Loc::Stack => return Err(format!("output {} in {}", p.name, p.loc)),
            _ => {}
        }
    }
    Ok(())
}

/// A C declaration of `name` with type `ty`: `uint8_t name[16]`.
fn c_decl(ty: &CType, name: &str, st: &Style, rec: &HashSet<String>) -> String {
    match ty {
        CType::Fn => format!("void (*{name})(void)"),
        CType::Ptr(Some(t)) if t == "fn" => format!("void (*{name})(void)"),
        CType::Array(t, n) => {
            // Names as the bound constants, numbers in C ($10 is not C):
            // `MAP_ITEMS/8` is `KIT_MAP_ITEMS/8`.
            let mut len = String::new();
            let b = n.as_bytes();
            let mut i = 0;
            while i < b.len() {
                let binary = b[i] == b'%' && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) && matches!(b.get(i + 1), Some(b'0' | b'1'));
                if b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' || binary {
                    let s = i;
                    i += 1;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1;
                    }
                    let tok = &n[s..i];
                    match eval::number(tok) {
                        Some(v) => len.push_str(&v.to_string()),
                        None => len.push_str(&st.constant(tok)),
                    }
                } else {
                    if b[i] != b' ' {
                        len.push(b[i] as char);
                    }
                    i += 1;
                }
            }
            c_decl(t, &format!("{name}[{len}]"), st, rec)
        }
        _ => {
            let t = c_type(ty, st, rec);
            if t.ends_with('*') { format!("{t}{name}") } else { format!("{t} {name}") }
        }
    }
}

/// A declaration with `const`/`volatile` (`q`, with a trailing space) on
/// the object itself: before the type for data (`const uint8_t x[4]`),
/// after the `*` for pointers (`void *const p`).
fn qualified(ty: &CType, q: &str, name: &str, st: &Style, rec: &HashSet<String>) -> String {
    let mut t = ty;
    while let CType::Array(e, _) = t {
        t = e;
    }
    let pointer = matches!(t, CType::Fn | CType::Callback(_)) || c_type(t, st, rec).ends_with('*');
    if pointer { c_decl(ty, &format!("{q}{name}"), st, rec) } else { format!("{q}{}", c_decl(ty, name, st, rec)) }
}

/// The C spelling of a scalar, pointer or record type.
pub fn c_type(ty: &CType, st: &Style, rec: &HashSet<String>) -> String {
    match ty {
        CType::U8 => "uint8_t".into(),
        CType::I8 => "int8_t".into(),
        CType::U16 => "uint16_t".into(),
        CType::I16 => "int16_t".into(),
        CType::U32 => "uint32_t".into(),
        CType::I32 => "int32_t".into(),
        CType::Bool => "bool".into(),
        CType::Char => "char".into(),
        CType::Fixed => "int32_t".into(),
        CType::Float => "float".into(),
        CType::Fn => "void (*)(void)".into(),
        CType::Callback(n) => st.name(n),
        CType::Ptr(None) => "void *".into(),
        CType::Ptr(Some(t)) => {
            // `ptr<const T>`: the routine only reads through it.
            let (konst, t) = match t.strip_prefix("const ") {
                Some(x) => ("const ", x.trim()),
                None => ("", t.as_str()),
            };
            match CType::parse(t) {
                Some(CType::Fn) => "void (*)(void)".into(),
                Some(s) => format!("{konst}{} *", c_type(&s, st, rec)),
                None if rec.contains(t) || st.imported.iter().any(|r| r.name == t) => format!("{konst}{} *", st.name(t)),
                None => format!("{konst}void *"),
            }
        }
        CType::Struct(n) => st.name(n),
        CType::Array(t, _) => format!("{} *", c_type(t, st, rec)),
        // (A record field binds as its parts; this is the integer part.)
        CType::Fixed8 { signed: true } => "int16_t".into(),
        CType::Fixed8 { signed: false } => "uint16_t".into(),
    }
}

fn c_param(ty: &CType, name: &str, st: &Style, rec: &HashSet<String>) -> String {
    let t = c_type(ty, st, rec);
    if t == "void (*)(void)" { format!("void (*{name})(void)") } else if t.ends_with('*') { format!("{t}{name}") } else { format!("{t} {name}") }
}

/// Does a callback's shape match the default ABI (so a C function can be
/// stored where it is expected)? Why not, if it does not.
pub fn default_abi_shape(cb: &Contract) -> Result<(), String> {
    let args: Vec<(String, CType)> = cb.inputs.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    let abi = crate::default_abi(&cb.name, &args, cb.outputs.first().map(|p| p.ty.clone()));
    for (p, q) in cb.inputs.iter().zip(&abi.inputs) {
        if p.loc != q.loc {
            return Err(format!("{} is in {}, a C function takes it in {}", p.name, p.loc, q.loc));
        }
    }
    if cb.outputs.len() > 1 {
        return Err("more than one output".into());
    }
    if let (Some(p), Some(q)) = (cb.outputs.first(), abi.outputs.first())
        && p.loc != q.loc
    {
        return Err(format!("the result is in {}, a C function returns it in {}", p.loc, q.loc));
    }
    let kept = abi.changed() - cb.changed();
    if !kept.is_empty() {
        return Err(format!("a C function may change {kept}, which the callback must keep (declare clobbers all)"));
    }
    Ok(())
}

/// The BASIC spelling of a type (M2 names).
/// Is `ptr<t>`'s `t` a record (not a scalar, `const` scalar or `fn`)?
fn is_record_name(t: &str) -> bool {
    let base = t.strip_prefix("const ").unwrap_or(t).trim();
    CType::parse(base).is_none() && !base.is_empty() && base.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn basic_type(ty: &CType, st: &Style) -> String {
    match ty {
        CType::U8 | CType::Bool | CType::Char => "UByte".into(),
        CType::I8 => "Byte".into(),
        // `ptr<record>`: the record's address, typed (`s.x` reads through
        // it; a zxc extension).
        CType::Ptr(Some(t)) if is_record_name(t) => format!("{} PTR", st.name(t.strip_prefix("const ").unwrap_or(t).trim())),
        CType::U16 | CType::Ptr(_) | CType::Fn | CType::Callback(_) => "UInteger".into(),
        CType::I16 => "Integer".into(),
        CType::U32 => "ULong".into(),
        CType::I32 => "Long".into(),
        CType::Fixed => "Fixed".into(),
        CType::Float => "Float".into(),
        CType::Struct(n) => st.name(n),
        CType::Array(t, _) => basic_type(t, st),
        // (A record field binds as its parts; this is the integer part.)
        CType::Fixed8 { signed: true } => "Integer".into(),
        CType::Fixed8 { signed: false } => "UInteger".into(),
    }
}

/// Does a type hold a 16.8 value (bound only as a record field's parts)?
fn has_fixed8(ty: &CType) -> bool {
    match ty {
        CType::Fixed8 { .. } => true,
        CType::Array(t, _) => has_fixed8(t),
        _ => false,
    }
}

/// A routine's one-line description, from the comment block above its
/// `;@` block (the Kit's header comments). A block may describe several
/// routines (`mus_play: ... mus_stop: ...`, or `ay_out writes ...
/// ay_silence mutes ...`): the routine's own entry or sentence; a block of
/// one routine gives its first sentence; else nothing (rather than
/// another routine's text).
fn doc(text: &str, line: usize, name: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut i = line.saturating_sub(1);
    // Up past the ;@ block to the prose; the routines it declares.
    let mut group: Vec<String> = Vec::new();
    let routine_of = |l: &str| -> Option<String> {
        let c = crate::contract_comment(l)?.trim_start();
        let id: String = c.chars().take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_').collect();
        (!id.is_empty() && c[id.len()..].starts_with('(')).then_some(id)
    };
    let mut j = i;
    while j < lines.len() && crate::contract_comment(lines[j]).is_some() {
        group.extend(routine_of(lines[j]));
        j += 1;
    }
    while i > 0 && crate::contract_comment(lines[i - 1]).is_some() {
        group.extend(routine_of(lines[i - 1]));
        i -= 1;
    }
    let mut out = Vec::new();
    while i > 0 {
        let l = lines[i - 1].trim();
        let Some(c) = l.strip_prefix(';') else { break };
        let c = c.trim_start_matches(';').trim();
        if c.chars().all(|ch| ch == '-' || ch == '=' || ch == '*') {
            if out.is_empty() {
                i -= 1;
                continue;
            }
            break;
        }
        out.push(c.to_string());
        i -= 1;
    }
    out.reverse();
    let text = out.join(" ");
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    // Where `n` starts a word in the text.
    let word_at = |n: &str| -> Vec<usize> {
        text.match_indices(n)
            .map(|(p, _)| p)
            .filter(|&p| (p == 0 || !is_word(text.as_bytes()[p - 1])) && text.as_bytes().get(p + n.len()).is_none_or(|b| !is_word(*b)))
            .collect()
    };
    // 1. The routine's entry `name: ...`, up to the next routine's entry.
    if let Some(&p) = word_at(name).iter().find(|&&p| text[p + name.len()..].starts_with(':')) {
        let body = text[p + name.len() + 1..].trim_start();
        let end = group
            .iter()
            .filter(|g| g.as_str() != name)
            .flat_map(|g| {
                let at = body.match_indices(&format!("{g}:")).map(|(q, _)| q).collect::<Vec<_>>();
                at.into_iter().filter(|&q| q == 0 || !is_word(body.as_bytes()[q - 1]))
            })
            .min()
            .unwrap_or(body.len());
        return clean(first_sentence(body[..end].trim()));
    }
    // 2. The sentence that starts with (else names) the routine.
    let sentences = sentences(&text);
    let starts = |s: &str| s.starts_with(name) && s.as_bytes().get(name.len()).is_none_or(|b| !is_word(*b));
    if let Some(s) = sentences.iter().find(|s| starts(s)) {
        return clean(s);
    }
    if group.len() > 1 {
        let mentions = |s: &str| {
            s.match_indices(name).any(|(p, _)| {
                (p == 0 || !is_word(s.as_bytes()[p - 1])) && s.as_bytes().get(p + name.len()).is_none_or(|b| !is_word(*b))
            })
        };
        return sentences.iter().find(|s| mentions(s)).map_or(String::new(), |s| clean(s));
    }
    // 3. A block of this routine alone: its first sentence.
    clean(sentences.first().map_or("", |s| s.as_str()))
}

/// The sentences of a text (a period followed by a space ends one, except
/// after an abbreviation such as "e.g.").
fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let s = first_sentence(rest);
        out.push(s.to_string());
        rest = rest[s.len()..].trim_start();
    }
    out
}

fn first_sentence(text: &str) -> &str {
    const ABBREV: &[&str] = &["e.g.", "i.e.", "etc.", "vs.", "cf.", "approx.", "max.", "min.", "no."];
    let mut from = 0;
    while let Some(p) = text[from..].find(". ") {
        let end = from + p + 1;
        let word_start = text[..end].rfind(|c: char| c.is_whitespace() || c == '(').map_or(0, |w| w + 1);
        let word = text[word_start..end].to_ascii_lowercase();
        if !ABBREV.contains(&word.as_str()) {
            return &text[..end];
        }
        from = end;
    }
    text
}

/// A doc line for a C comment: at most 240 characters (cut at a word).
fn clean(s: &str) -> String {
    let mut s = s.trim().to_string();
    if s.len() > 240 {
        let mut cut = 237;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        if let Some(w) = s[..cut].rfind(' ') {
            cut = w;
        }
        s.truncate(cut);
        s.push_str("...");
    }
    s.replace("*/", "* /")
}

/// Generate the bindings for a set of files. `value` gives the values of
/// constants (the project's EQUs and `[kit]` configuration).
pub fn generate(files: &[Source], value: &dyn Fn(&str) -> Option<i64>, st: &Style) -> Bindings {
    let mut b = Bindings::default();
    let all_structs: Vec<StructDecl> = files.iter().flat_map(|f| f.decls.structs.iter().cloned()).collect();
    let (records, errs) = records(&all_structs, value);
    let struct_file = |line: usize, name: &str| {
        files.iter().find(|f| f.decls.structs.iter().any(|s| s.name == name || s.fields.iter().any(|x| x.line == line))).map_or("?", |f| f.file)
    };
    for (line, e) in errs {
        let file = all_structs.iter().find(|s| s.line == line || s.fields.iter().any(|f| f.line == line)).map_or("?", |s| struct_file(line, &s.name));
        b.errors.push(format!("{file}:{line}: {e}"));
    }
    // The records known by name: these files' and the imported ones
    // (asm.h's variables may be the Kit's records; kit.h declares them).
    let known: Vec<Record> = records.iter().chain(st.imported.iter().filter(|r| !records.iter().any(|x| x.name == r.name))).cloned().collect();
    let rec: HashSet<String> = known.iter().map(|r| r.name.clone()).collect();
    let guard = format!("__{}_H", st.file.to_ascii_uppercase());
    let banner_files: Vec<&str> = files.iter().map(|f| f.file).collect();
    let c = &mut b.c;
    let _ = writeln!(c, "/* build/include/{}.h - generated from {} - do not edit */", st.file, summarize(&banner_files));
    let _ = writeln!(c, "#ifndef {guard}\n#define {guard}\n#include <stdint.h>\n#include <stdbool.h>\n");
    let bas = &mut b.basic;
    let _ = writeln!(bas, "' build/include/{}.bas - generated from {} - do not edit", st.file, summarize(&banner_files));

    // Constants and configuration.
    let mut defined = HashSet::new();
    // (file, line, name, required, the const, the asm's spelling of the
    // value: hex or binary is kept hex.)
    let mut consts: Vec<(&str, usize, String, bool, Option<&crate::ConstDecl>, Option<String>)> = Vec::new();
    let texts: Vec<&str> = files.iter().map(|f| f.text).collect();
    for f in files {
        for k in &f.decls.configs {
            consts.push((f.file, k.line, k.name.clone(), false, None, k.default.clone()));
        }
        for k in &f.decls.reserves {
            // A zero-size reserve is only another name for an address.
            if eval::eval(&k.size, value) == Ok(0) {
                continue;
            }
            consts.push((f.file, k.line, k.name.clone(), false, None, None));
        }
        for k in &f.decls.consts {
            let written = k.value.clone().or_else(|| std::iter::once(f.text).chain(texts.iter().copied()).find_map(|t| equ_text(t, &k.name)).map(str::to_string));
            consts.push((f.file, k.line, k.name.clone(), true, Some(k), written));
            // A value written on the line must be the EQU's.
            if let (Some(w), Some(v)) = (k.value.as_deref(), value(&k.name)) {
                match eval::eval(w, value) {
                    Ok(w) if w == v => {}
                    Ok(w) => b.errors.push(format!("{}:{}: const {} is {w} here but {v} in the code", f.file, k.line, k.name)),
                    Err(e) => b.errors.push(format!("{}:{}: const {}: {e}", f.file, k.line, k.name)),
                }
            }
        }
    }
    let mut flags: Vec<String> = Vec::new();
    if !consts.is_empty() {
        let _ = writeln!(c, "/* constants */");
        for (file, line, name, required, decl, written) in consts {
            if !defined.insert(name.clone()) {
                continue;
            }
            match value(&name) {
                Some(v) => {
                    let cn = st.constant(&name);
                    let ty = decl.and_then(|d| d.ty.clone());
                    let flag = decl.is_some_and(|d| d.flag);
                    // Hex past a byte (addresses), and where the asm writes
                    // the value in hex or binary (masks: `IN_FIRE equ $10`).
                    let hex = v > 255 || (v >= 0 && written.as_deref().is_some_and(|w| hex_written(w) && eval::eval(w, value) == Ok(v)));
                    let digits = if v > 255 { 4 } else { 2 };
                    let cv = if v < 0 { format!("({v})") } else if hex { format!("0x{v:0digits$X}") } else { v.to_string() };
                    let _ = writeln!(c, "#define {cn} {cv}{}", if flag { " /* flag */" } else { "" });
                    // A text code: also as a string, for literal
                    // concatenation (`"A" KIT_TXT_NL_S "B"`).
                    if ty == Some(CType::Char) && (0..=255).contains(&v) {
                        let _ = writeln!(c, "#define {cn}_S \"\\x{v:02X}\"");
                    }
                    // BASIC: typed, in hex past a byte (as the asm writes
                    // addresses).
                    let bt = match &ty {
                        Some(t) => basic_type(t, st),
                        None if (0..=255).contains(&v) => "UByte".into(),
                        None if (-128..0).contains(&v) => "Byte".into(),
                        None if (0..=0xFFFF).contains(&v) => "UInteger".into(),
                        None if (-0x8000..0).contains(&v) => "Integer".into(),
                        None if v >= 0 => "ULong".into(),
                        None => "Long".into(),
                    };
                    let bv = if hex { format!("${v:0digits$X}") } else { v.to_string() };
                    let _ = writeln!(bas, "CONST {cn} AS {bt} = {bv}");
                    if flag {
                        flags.push(cn);
                    }
                }
                None if required => b.errors.push(format!("{file}:{line}: const {name}: no value (not an EQU the build can compute)")),
                // A config left unset, a block the game places itself.
                None => {}
            }
        }
        let _ = writeln!(c);
    }
    if !flags.is_empty() {
        // Bits tested with bAND / &: zxc warns about a logical AND on them.
        for chunk in flags.chunks(8) {
            let _ = writeln!(c, "#pragma zxc flags {}", chunk.join(" "));
            let _ = writeln!(bas, "#pragma zxc_flags = \"{}\"", chunk.join(" "));
        }
        let _ = writeln!(c);
    }

    // Records: the names first (records may point at each other, and
    // callbacks take them).
    for r in &records {
        let n = st.name(&r.name);
        let _ = writeln!(c, "typedef struct {n} {n};");
    }
    if !records.is_empty() {
        let _ = writeln!(c);
    }

    // Callback shapes (before the records that hold them).
    for f in files {
        for cb in &f.decls.callbacks {
            let n = st.name(&cb.name);
            match default_abi_shape(cb) {
                Ok(()) => {
                    let ret = cb.outputs.first().map_or("void".to_string(), |p| c_type(&p.ty, st, &rec));
                    let params: Vec<String> = cb.inputs.iter().map(|p| c_param(&p.ty, &c_ident(&p.name), st, &rec)).collect();
                    let params = if params.is_empty() { "void".to_string() } else { params.join(", ") };
                    let _ = writeln!(c, "/* {}:{}  {} */
typedef {ret} (*{n})({params});", f.file, cb.line, cb.to_line());
                }
                Err(e) => {
                    let _ = writeln!(c, "/* {}:{}  {}: not the C calling convention ({e}): asm routines only */
typedef void *{n};", f.file, cb.line, cb.to_line());
                }
            }
            // The shape, for zxc's check of the routine given (BASIC:
            // `@sub` has no type to compare).
            let ins: Vec<String> = cb.inputs.iter().map(|p| format!("{}={}:{}", p.loc, p.name, p.ty)).collect();
            let outs: Vec<String> = cb.outputs.iter().map(|p| format!("{}={}:{}", p.loc, p.name, p.ty)).collect();
            let shape = if outs.is_empty() { format!("{}({})", cb.name, ins.join(", ")) } else { format!("{}({}) -> {}", cb.name, ins.join(", "), outs.join(", ")) };
            let _ = writeln!(bas, "#pragma zxc_callback = \"{shape}\"");
        }
    }
    if files.iter().any(|f| !f.decls.callbacks.is_empty()) {
        let _ = writeln!(c);
    }

    let mut readonly: Vec<String> = Vec::new();
    for r in &records {
        let n = st.name(&r.name);
        let _ = writeln!(c, "struct {n} {{");
        let _ = writeln!(bas, "TYPE {n}");
        // Gaps are padding fields in both languages, so each field is at
        // the record's offset (the BASIC bounds are explicit: the same
        // under --sinclair's array base 1).
        let bas_pad = |bas: &mut String, at: u16, n: u16| {
            let _ = if n == 1 {
                writeln!(bas, "    _pad{at} AS UByte ' +{at}")
            } else {
                writeln!(bas, "    _pad{at}(0 TO {}) AS UByte ' +{at}", n - 1)
            };
        };
        let mut at = 0u16;
        for f in &r.fields {
            if f.offset > at {
                let _ = writeln!(c, "    uint8_t _pad{at}[{}];", f.offset - at);
                bas_pad(bas, at, f.offset - at);
            }
            // `readonly`: const (the Kit writes it); `volatile`: the
            // interrupt does.
            let q = match (f.readonly, f.volatile) {
                (true, true) => "const volatile ",
                (true, false) => "const ",
                (false, true) => "volatile ",
                (false, false) => "",
            };
            let by = f.by.as_ref().map_or(String::new(), |b| format!(", set by {}", st.name(b)));
            let note = if f.readonly { format!(" readonly{by}") } else { String::new() };
            if let CType::Fixed8 { .. } = f.ty {
                // 16.8: the fraction byte, then the integer part (what the
                // game mostly uses: `a->x`); the debugger shows them as one.
                let frac = format!("{}_frac", f.name);
                if r.fields.iter().any(|x| x.name == frac) {
                    b.errors.push(format!("struct {}: field {frac} is also the name of {}'s fraction byte", r.name, f.name));
                }
                let int = if f.ty.signed() { CType::I16 } else { CType::U16 };
                let _ = writeln!(c, "    {};{}", qualified(&CType::U8, q, &c_ident(&frac), st, &rec), format_args!(" /* +{} fraction of {} (1/256){note} */", f.offset, f.name));
                let _ = writeln!(c, "    {};{}", qualified(&int, q, &c_ident(&f.name), st, &rec), format_args!(" /* +{} (16.8 with {frac}){note} */", f.offset + 1));
                let _ = writeln!(bas, "    {frac} AS UByte ' +{} fraction of {} (1/256)", f.offset, f.name);
                let _ = writeln!(bas, "    {} AS {} ' +{} (16.8 with {frac})", f.name, basic_type(&int, st), f.offset + 1);
                if f.readonly {
                    let by = f.by.as_ref().map_or("?".to_string(), |b| st.name(b));
                    readonly.push(format!("{n}.{frac}={by}"));
                    readonly.push(format!("{n}.{}={by}", f.name));
                }
                at = f.offset + f.size;
                continue;
            }
            if has_fixed8(&f.ty) {
                b.errors.push(format!("struct {}: field {}: {} binds only as a single record field", r.name, f.name, f.ty));
            }
            let _ = writeln!(c, "    {};{}", qualified(&f.ty, q, &c_ident(&f.name), st, &rec), format_args!(" /* +{}{note} */", f.offset));
            if f.readonly {
                readonly.push(format!("{n}.{}={}", f.name, f.by.as_ref().map_or("?".to_string(), |b| st.name(b))));
            }
            let dims = basic_dims(&f.ty, value, false);
            let _ = writeln!(bas, "    {}{dims} AS {} ' +{}", f.name, basic_type(&f.ty, st), f.offset);
            at = f.offset + f.size;
        }
        if r.size > at {
            let _ = writeln!(c, "    uint8_t _pad{at}[{}];", r.size - at);
            bas_pad(bas, at, r.size - at);
        }
        let _ = writeln!(c, "}}; /* {n}: {} bytes */\n", r.size);
        let _ = writeln!(bas, "END TYPE");
    }

    // Variables.
    let mut any_var = false;
    for f in files {
        for v in &f.decls.vars {
            if !any_var {
                let _ = writeln!(c, "/* variables */");
                any_var = true;
            }
            let cn = st.name(&v.name);
            if let Err(e) = type_size(&v.ty, &known, value) {
                b.errors.push(format!("{}:{}: var {}: {e}", f.file, v.line, v.name));
                continue;
            }
            // The C name of a record type too (`;@ var pf_plat:pf_plat[4]`):
            // kit.h could not declare both.
            if records.iter().any(|r| st.name(&r.name) == cn) {
                b.errors.push(format!(
                    "{}:{}: var {}: its C name {cn} is also the record type {cn} (`;@ struct {}`): rename the variable (e.g. {}s)",
                    f.file, v.line, v.name, v.name, v.name
                ));
                continue;
            }
            if has_fixed8(&v.ty) {
                b.errors.push(format!("{}:{}: var {}: {} is for record fields (C and BASIC see its parts)", f.file, v.line, v.name, v.ty));
                continue;
            }
            let q = match (v.readonly, v.volatile) {
                (true, true) => "const volatile ",
                (true, false) => "const ",
                (false, true) => "volatile ",
                (false, false) => "",
            };
            // At a known address (an EQU): `__at`, so the compiler folds
            // `&tab[i]` as it would a cast constant.
            let at = value(v.label()).filter(|a| (0..=0xFFFF).contains(a)).map_or(String::new(), |a| format!(" __at(0x{a:04X})"));
            let _ = writeln!(c, "extern {}{at}; /* {} */", qualified(&v.ty, q, &cn, st, &rec), v.label());
            if v.readonly {
                readonly.push(format!("{cn}={}", v.by.as_ref().map_or("?".to_string(), |b| st.name(b))));
            }
            // A table (`T[N]`) is a BASIC array: `kit_spr(i).x`; `T[]`
            // an array of unknown length (its name is its address).
            let dims = basic_dims(&v.ty, value, true);
            let _ = writeln!(bas, "DECLARE EXTERN {cn}{dims} AS {} AT \"{}\"", basic_type(&v.ty, st), v.label());
            b.aliases.push((format!("_{cn}"), v.label().to_string()));
        }
    }
    if any_var {
        let _ = writeln!(c);
    }
    if !readonly.is_empty() {
        // Written only by the Kit: zxc names the routine when a game
        // writes one.
        for chunk in readonly.chunks(6) {
            let _ = writeln!(c, "#pragma zxc readonly {}", chunk.join(" "));
            let _ = writeln!(bas, "#pragma zxc_readonly = \"{}\"", chunk.join(" "));
        }
        let _ = writeln!(c);
    }

    // Routines: the public ones, then the internal ones (the Kit's own,
    // for its tests: `#define KIT_INTERNAL`).
    let _ = writeln!(c, "/* routines */");
    let mut internal_c = String::new();
    let mut internal_bas = String::new();
    let mut internal_names: Vec<String> = Vec::new();
    for f in files {
        for k in &f.decls.contracts {
            if let Err(e) = callable(k) {
                b.skipped.push((k.name.clone(), e.clone()));
                let _ = writeln!(c, "/* {}: not callable from C ({e}) */", k.name);
                continue;
            }
            let cn = st.name(&k.name);
            // Its C name a record's, a callback's or a variable's too
            // (K6: `;@ struct scl_layer` and `scl_layer()`): kit.h could
            // not declare both.
            let clash = if records.iter().any(|r| st.name(&r.name) == cn) {
                Some("record type")
            } else if files.iter().any(|g| g.decls.callbacks.iter().any(|x| st.name(&x.name) == cn)) {
                Some("callback type")
            } else if files.iter().any(|g| g.decls.vars.iter().any(|v| st.name(&v.name) == cn)) {
                Some("variable")
            } else {
                None
            };
            if let Some(what) = clash {
                b.errors.push(format!(
                    "{}:{}: routine {}: its C name {cn} is also the {what} {cn}, and kit.h cannot declare both: rename one of them",
                    f.file, k.line, k.name
                ));
                continue;
            }
            let (cout, bout) = if k.internal {
                internal_names.push(cn.clone());
                (&mut internal_c, &mut internal_bas)
            } else {
                (&mut *c, &mut *bas)
            };
            let d = match &k.doc {
                Some(d) => clean(d),
                None => doc(f.text, k.line, &k.name),
            };
            let notes = notes(k);
            let sep = if d.is_empty() && notes.is_empty() { "" } else { ": " };
            let space = if d.is_empty() || notes.is_empty() { "" } else { " " };
            let _ = writeln!(cout, "/* {}:{}  {}{sep}{d}{space}{notes} */", f.file, k.line, k.name);
            let (cproto, bproto) = prototype(k, &cn, st, &rec);
            let line = k.to_line().replace('\\', "\\\\").replace('"', "\\\"");
            let _ = writeln!(cout, "{cproto}\n    __contract(\"{line}\");");
            let text = format!("{cn}{sep}{d}{space}{notes} ({}:{})", f.file, k.line);
            for l in wrap(&text, 74) {
                let _ = writeln!(bout, "' {l}");
            }
            let _ = writeln!(bout, "{bproto} _\n    CONTRACT \"{}\"", k.to_line().replace('"', "\"\""));
        }
    }
    if !internal_names.is_empty() {
        let _ = writeln!(c, "\n/* The Kit's internal routines: its own tests #define KIT_INTERNAL. */\n#ifdef KIT_INTERNAL\n{internal_c}#else");
        let _ = writeln!(bas, "' The Kit's internal routines: its own tests #define KIT_INTERNAL.\n#ifdef KIT_INTERNAL\n{internal_bas}#else");
        for chunk in internal_names.chunks(8) {
            let _ = writeln!(c, "#pragma zxc internal {}", chunk.join(" "));
            let _ = writeln!(bas, "#pragma zxc_internal = \"{}\"", chunk.join(" "));
        }
        let _ = writeln!(c, "#endif");
        let _ = writeln!(bas, "#endif");
    }
    let _ = writeln!(c, "\n#endif");
    b.records = records;
    b
}

/// BASIC bounds of a table type: `(0 TO 23, 0 TO 31)`; `()` for `T[]`
/// (variables only).
fn basic_dims(ty: &CType, value: &dyn Fn(&str) -> Option<i64>, open: bool) -> String {
    let mut dims = Vec::new();
    let mut t = ty;
    while let CType::Array(e, n) = t {
        match array_len(n, value) {
            Ok(l) if l > 0 => dims.push(format!("0 TO {}", l - 1)),
            _ if n.is_empty() && open && dims.is_empty() => return "()".into(),
            _ => dims.push("0 TO 0".into()),
        }
        t = e;
    }
    if dims.is_empty() { String::new() } else { format!("({})", dims.join(", ")) }
}

/// Cost, requirements and optional outputs, for the docs:
/// `102 T; optional out: seed`.
fn notes(k: &Contract) -> String {
    let mut v = Vec::new();
    if let Some(c) = &k.cost {
        v.push(format!("{c} T"));
    }
    for r in &k.requires {
        v.push(format!("requires {r}"));
    }
    let outs: Vec<&str> = k.extra_outputs().iter().map(|p| p.name.as_str()).collect();
    if !outs.is_empty() {
        v.push(format!("optional out: {}", outs.join(", ")));
    }
    clean(&v.join("; "))
}

/// Words joined into lines of at most `width` characters.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for w in text.split_whitespace() {
        if !line.is_empty() && line.len() + 1 + w.len() > width {
            out.push(std::mem::take(&mut line));
            line.push_str("  ");
        }
        if !line.is_empty() && !line.ends_with("  ") {
            line.push(' ');
        }
        line.push_str(w);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

fn summarize(files: &[&str]) -> String {
    match files {
        [] => "nothing".into(),
        [one] => one.to_string(),
        _ => {
            let dir = files[0].rsplit_once('/').map(|(d, _)| d);
            match dir {
                Some(d) if files.iter().all(|f| f.rsplit_once('/').map(|(d, _)| d) == dir) => format!("{d}/*.asm"),
                _ => files.join(", "),
            }
        }
    }
}

/// The C prototype of a routine as `kit.h`/`asm.h` declare it (`records`:
/// the record names in scope), or why it is not callable from C.
pub fn c_prototype(k: &Contract, st: &Style, records: &HashSet<String>) -> Result<String, String> {
    callable(k)?;
    Ok(prototype(k, &st.name(&k.name), st, records).0)
}

/// The `DECLARE` line of a routine as `kit.bas`/`asm.bas` have it (without
/// its `CONTRACT` text), or why it is not callable from BASIC.
pub fn basic_prototype(k: &Contract, st: &Style, records: &HashSet<String>) -> Result<String, String> {
    callable(k)?;
    Ok(prototype(k, &st.name(&k.name), st, records).1)
}

fn prototype(k: &Contract, cn: &str, st: &Style, rec: &HashSet<String>) -> (String, String) {
    let mut cparams = Vec::new();
    let mut bparams = Vec::new();
    let mut names = HashSet::new();
    for p in &k.inputs {
        let n = c_ident(&p.name);
        names.insert(n.clone());
        cparams.push(c_param(&p.ty, &n, st, rec));
        bparams.push(format!("{} AS {}", p.name, basic_type(&p.ty, st)));
    }
    for p in k.extra_outputs() {
        let mut n = c_ident(&p.name);
        if !names.insert(n.clone()) {
            n = format!("{n}_out");
        }
        cparams.push(format!("{} *{n} /* optional out */", c_type(&p.ty, st, rec)).replace("* *", "**"));
        // (BASIC names are case-insensitive under --ignore-case: the same
        // renaming keeps them apart.)
        let bn = if n == c_ident(&p.name) { p.name.clone() } else { format!("{}_out", p.name) };
        bparams.push(format!("BYREF {bn} AS {}", basic_type(&p.ty, st)));
    }
    let ret = k.outputs.first();
    let cret = ret.map_or("void".to_string(), |p: &Param| c_type(&p.ty, st, rec));
    let noreturn = if k.noreturn { "__attribute__((noreturn)) " } else { "" };
    let params = if cparams.is_empty() { "void".to_string() } else { cparams.join(", ") };
    let sep = if cret.ends_with('*') { "" } else { " " };
    let cp = format!("{noreturn}{cret}{sep}{cn}({params})");
    let bp = match ret {
        Some(p) => format!("DECLARE FUNCTION {cn}({}) AS {}", bparams.join(", "), basic_type(&p.ty, st)),
        None => format!("DECLARE SUB {cn}({})", bparams.join(", ")),
    };
    (cp, bp)
}

/// Values for constant expressions: the EQUs of the given texts (in
/// order, each seeing the ones before) over `known`.
pub fn values(texts: &[&str], known: &HashMap<String, i64>) -> HashMap<String, i64> {
    let mut all = known.clone();
    for t in texts {
        let v = eval::equ_values(t, &all);
        all.extend(v);
    }
    all
}

/// The expression of `name`'s EQU in `text` (`IN_FIRE equ $10` gives
/// `$10`), as [`eval::equ_values`] reads the line.
fn equ_text<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let code = line.split(';').next().unwrap_or("");
        let rest = code.strip_prefix(name)?;
        if rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        let rest = rest.trim_start().trim_start_matches(':').trim_start();
        let (kw, expr) = rest.split_once(char::is_whitespace)?;
        kw.eq_ignore_ascii_case("equ").then(|| expr.trim())
    })
}

/// Does an asm expression write a number in hex or binary (`$10`,
/// `0x10`, `#10`, `10h`, `%0101`, `0b0101`)? Such values stay hex in
/// the bindings (ERGONOMICS F12: masks read as masks).
fn hex_written(expr: &str) -> bool {
    let mut words = Vec::new();
    let mut cur = String::new();
    for ch in expr.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '$' | '#' | '%' | '_') {
            cur.push(ch);
        } else if !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
    }
    words.push(cur);
    words.iter().any(|w| {
        let l = w.to_ascii_lowercase();
        let digits = |s: &str, radix: u32| !s.is_empty() && s.chars().all(|c| c.is_digit(radix) || c == '_');
        l.strip_prefix('$').or_else(|| l.strip_prefix('#')).or_else(|| l.strip_prefix("0x")).is_some_and(|h| digits(h, 16))
            || l.strip_prefix('%').or_else(|| l.strip_prefix("0b")).is_some_and(|b| digits(b, 2))
            || (l.starts_with(|c: char| c.is_ascii_digit()) && l.strip_suffix('h').is_some_and(|h| digits(h, 16)))
    })
}

/// Lines of `text` the assembler leaves out: inside `IF expr` (0),
/// `IFDEF name` (not defined) or `IFNDEF name` (defined) blocks, or their
/// `ELSE` halves. A condition that cannot be evaluated counts as true.
/// (`dead[i]` is 0-based line i.)
pub fn dead_lines(text: &str, value: &dyn Fn(&str) -> Option<i64>) -> Vec<bool> {
    let mut out = Vec::new();
    // Per open block: (this branch assembled, the enclosing one assembled).
    let mut stack: Vec<(bool, bool)> = Vec::new();
    for line in text.lines() {
        let code = line.split(';').next().unwrap_or("").trim();
        let mut w = code.splitn(2, char::is_whitespace);
        let op = w.next().unwrap_or("").to_ascii_uppercase();
        let arg = w.next().unwrap_or("").trim();
        let live = stack.last().is_none_or(|s| s.0);
        // An indented directive (a label in column 0 is not one).
        let directive = line.starts_with(char::is_whitespace);
        match op.as_str() {
            "IF" | "IFDEF" | "IFNDEF" if directive => {
                let c = match op.as_str() {
                    "IF" => eval::eval(arg, value).map_or(true, |v| v != 0),
                    "IFDEF" => value(arg).is_some(),
                    _ => value(arg).is_none(),
                };
                out.push(!live);
                stack.push((live && c, live));
            }
            "ELSE" if directive && !stack.is_empty() => {
                out.push(!live);
                let (this, outer) = stack.pop().unwrap();
                stack.push((outer && !this, outer));
            }
            "ENDIF" if directive && !stack.is_empty() => {
                out.push(!live);
                stack.pop();
            }
            _ => out.push(!live),
        }
    }
    out
}

/// `d` without the routines, variables and constants the assembler
/// leaves out (`dead_lines`).
pub fn assembled(d: &Declarations, dead: &[bool]) -> Declarations {
    let live = |line: usize| !line.checked_sub(1).and_then(|i| dead.get(i).copied()).unwrap_or(false);
    let mut d = d.clone();
    d.contracts.retain(|c| live(c.line));
    d.vars.retain(|v| live(v.line));
    d.consts.retain(|c| live(c.line));
    d
}

/// A `DECLARE` line of a generated `.bas` read back (for tests until the
/// BASIC compiler exists): name, parameters (name, type, byref), result
/// type, contract text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BasicDecl {
    pub name: String,
    pub params: Vec<(String, String, bool)>,
    pub result: Option<String>,
    pub contract: String,
}

/// Read the `DECLARE SUB` / `DECLARE FUNCTION` statements of a `.bas`
/// (joined across ` _` continuations).
pub fn read_basic(text: &str) -> Result<Vec<BasicDecl>, String> {
    let mut out = Vec::new();
    let mut stmt = String::new();
    for (n, line) in text.lines().enumerate() {
        let l = line.trim();
        if l.starts_with('\'') || l.is_empty() && stmt.is_empty() {
            continue;
        }
        if let Some(x) = l.strip_suffix(" _") {
            stmt.push_str(x);
            stmt.push(' ');
            continue;
        }
        stmt.push_str(l);
        let s = std::mem::take(&mut stmt);
        let Some(rest) = s.strip_prefix("DECLARE ") else { continue };
        let err = |m: &str| format!("line {}: {m}: {s}", n + 1);
        let (kind, rest) = rest.split_once(' ').ok_or_else(|| err("expected SUB or FUNCTION"))?;
        if kind == "EXTERN" {
            continue;
        }
        if kind != "SUB" && kind != "FUNCTION" {
            return Err(err("expected SUB, FUNCTION or EXTERN"));
        }
        let open = rest.find('(').ok_or_else(|| err("expected ("))?;
        let close = rest.find(')').ok_or_else(|| err("expected )"))?;
        let name = rest[..open].trim().to_string();
        let mut params = Vec::new();
        for p in rest[open + 1..close].split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (byref, p) = match p.strip_prefix("BYREF ") {
                Some(p) => (true, p),
                None => (false, p),
            };
            let (n, t) = p.split_once(" AS ").ok_or_else(|| err("expected NAME AS TYPE"))?;
            params.push((n.trim().to_string(), t.trim().to_string(), byref));
        }
        let tail = rest[close + 1..].trim();
        let (result, tail) = match tail.strip_prefix("AS ") {
            Some(t) => {
                let (ty, rest) = t.split_once(' ').ok_or_else(|| err("expected CONTRACT"))?;
                // `AS name PTR`.
                match rest.trim_start().strip_prefix("PTR") {
                    Some(r) if r.is_empty() || r.starts_with(' ') => (Some(format!("{ty} PTR")), r.trim()),
                    _ => (Some(ty.to_string()), rest.trim()),
                }
            }
            None => (None, tail),
        };
        if (kind == "FUNCTION") != result.is_some() {
            return Err(err("a FUNCTION has a result type, a SUB none"));
        }
        let q = tail.strip_prefix("CONTRACT \"").and_then(|t| t.strip_suffix('"')).ok_or_else(|| err("expected CONTRACT \"...\""))?;
        out.push(BasicDecl { name, params, result, contract: q.replace("\"\"", "\"") });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_source;

    const SRC: &str = "\
SPR_SLOTS equ 8
S_X equ 1
;@ module sprites uses core
;@ config SPR_SLOTS 8
;@ const S_X
;@ struct sprite 8
;@   field flags:u8
;@   field x:u8 @S_X
;@   field y:u8
;@   field frame:ptr<u8>
;@   field next:ptr<sprite>
;@ callback task_fn(A=elapsed:u8)
;@   clobbers all
;@ struct task
;@   field routine:fn<task_fn>
;@   field period:u8
;@   field hook:fn
;@ struct world
;@   field sprites:sprite[SPR_SLOTS]
;@   field score:u8[4]
;@ var spr_tab:sprite[SPR_SLOTS]
;@ var frames:u16 volatile

; spr_slot: the address of slot A. Clobbers nothing else.
;@ spr_slot(A=slot:u8) -> IX=s:ptr<sprite>
;@   clobbers AF
spr_slot:
    ret
;@ any_key() -> NZ=pressed:bool clobbers AF
;@ rand() -> A=value:u8, HL=seed:u16 clobbers F cost 102
;@ halt_forever() noreturn
";

    fn bindings() -> Bindings {
        let d = parse_source(SRC);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        let v = values(&[SRC], &HashMap::new());
        generate(&[Source { file: "kit/sprites.asm", decls: &d, text: SRC }], &|n| v.get(n).copied(), &Style::kit())
    }

    #[test]
    fn records_lay_out() {
        let b = bindings();
        assert!(b.errors.is_empty(), "{:?}", b.errors);
        let s = &b.records[0];
        assert_eq!(s.size, 8);
        assert_eq!((s.field("x").unwrap().offset, s.field("frame").unwrap().offset, s.field("next").unwrap().offset), (1, 3, 5));
        assert_eq!(b.records[2].size, 68);
        assert!(b.c.contains("typedef void (*kit_task_fn)(uint8_t elapsed);"), "{}", b.c);
        assert!(b.c.contains("    kit_task_fn routine; /* +0 */\n    uint8_t period; /* +2 */\n    void (*hook)(void); /* +3 */"), "{}", b.c);
        assert!(b.c.contains("typedef struct kit_sprite kit_sprite;\n"), "{}", b.c);
        assert!(b.c.contains("struct kit_sprite {\n    uint8_t flags; /* +0 */\n    uint8_t x; /* +1 */"), "{}", b.c);
        assert!(b.c.contains("    kit_sprite sprites[KIT_SPR_SLOTS]; /* +0 */"), "{}", b.c);
        assert!(b.c.contains("    uint8_t *frame; /* +3 */\n    kit_sprite *next; /* +5 */\n    uint8_t _pad7[1];\n}; /* kit_sprite: 8 bytes */"), "{}", b.c);
        assert!(b.c.contains("extern kit_sprite kit_spr_tab[KIT_SPR_SLOTS]; /* spr_tab */"));
        assert!(b.c.contains("extern volatile uint16_t kit_frames; /* frames */"));
        assert!(b.c.contains("#define KIT_SPR_SLOTS 8\n#define KIT_S_X 1"));
        assert_eq!(b.aliases[1], ("_kit_frames".into(), "frames".into()));
    }

    #[test]
    fn overlapping_fields_are_errors() {
        let src = ";@ struct a\n;@   field x:u16\n;@   field y:u8 @1\n;@ struct b 1\n;@   field z:u16\n";
        let d = parse_source(src);
        let (_, e) = records(&d.structs, &|_| None);
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(e[0].1.contains("overlaps x"));
        assert!(e[1].1.contains("smaller"));
        let d = parse_source(";@ struct a\n;@   field x:a\n");
        assert!(records(&d.structs, &|_| None).1[0].1.contains("contains itself"));
    }

    #[test]
    fn prototypes() {
        let b = bindings();
        assert!(b.c.contains("/* kit/sprites.asm:25  spr_slot: the address of slot A. */\nkit_sprite *kit_spr_slot(uint8_t slot)\n    __contract(\"spr_slot(A=slot:u8) -> IX=s:ptr<sprite> clobbers AF\");"), "{}", b.c);
        assert!(b.c.contains("bool kit_any_key(void)\n    __contract(\"any_key() -> NZ=pressed:bool clobbers AF\");"));
        assert!(b.c.contains("uint8_t kit_rand(uint16_t *seed /* optional out */)\n"), "{}", b.c);
        assert!(b.c.contains("/* kit/sprites.asm:30  rand: 102 T; optional out: seed */"), "{}", b.c);
        assert!(b.basic.contains("' kit_rand: 102 T; optional out: seed (kit/sprites.asm:30)\nDECLARE FUNCTION kit_rand"), "{}", b.basic);
        assert!(b.c.contains("__attribute__((noreturn)) void kit_halt_forever(void)"));
        let d = read_basic(&b.basic).unwrap();
        assert_eq!(d.len(), 4);
        assert_eq!(d[2].params, vec![("seed".to_string(), "UInteger".to_string(), true)]);
        assert_eq!(d[2].result.as_deref(), Some("UByte"));
        assert_eq!(crate::parse_one(&d[0].contract).unwrap().name, "spr_slot");
        assert!(b.basic.contains("DECLARE EXTERN kit_frames AS UInteger AT \"frames\""));
        assert!(b.basic.contains("TYPE kit_sprite\n    flags AS UByte ' +0"));
    }

    /// ERGONOMICS F12: a value the asm writes in hex or binary (a mask)
    /// stays hex in kit.h and kit.bas; decimal ones stay decimal;
    /// addresses are hex as before. A zero-size reserve is only another
    /// name for an address: not bound (its EQU still assembles).
    #[test]
    fn constants_keep_the_asm_radix() {
        let src = "\
IN_RIGHT    equ $01
IN_FIRE     equ %00010000       ; fire
IN_ANY      equ IN_RIGHT | $0E
LIVES       equ 3
SHIFT:      equ 0x07
NEG         equ -$10
;@ module input
;@ config IN_KEYS $1F
;@ config IN_DELAY 12
;@ const IN_RIGHT flag
;@ const IN_FIRE flag
;@ const IN_ANY
;@ const LIVES
;@ const SHIFT
;@ const NEG
;@ reserve IN_BUF 256 page
;@ reserve IN_LOG 8*IN_DELAY*0
";
        let d = parse_source(src);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        let mut v = values(&[src], &HashMap::new());
        v.insert("IN_KEYS".into(), 0x1F);
        v.insert("IN_DELAY".into(), 12);
        v.insert("IN_BUF".into(), 0xB000);
        v.insert("IN_LOG".into(), 0xB000);
        let b = generate(&[Source { file: "kit/input.asm", decls: &d, text: src }], &|n| v.get(n).copied(), &Style::kit());
        assert!(b.errors.is_empty(), "{:?}", b.errors);
        for want in [
            "#define KIT_IN_KEYS 0x1F\n",
            "#define KIT_IN_DELAY 12\n",
            "#define KIT_IN_BUF 0xB000\n",
            "#define KIT_IN_RIGHT 0x01 /* flag */\n",
            "#define KIT_IN_FIRE 0x10 /* flag */\n",
            "#define KIT_IN_ANY 0x0F\n",
            "#define KIT_LIVES 3\n",
            "#define KIT_SHIFT 0x07\n",
            "#define KIT_NEG (-16)\n",
        ] {
            assert!(b.c.contains(want), "{want:?} in\n{}", b.c);
        }
        for want in [
            "CONST KIT_IN_KEYS AS UByte = $1F\n",
            "CONST KIT_IN_DELAY AS UByte = 12\n",
            "CONST KIT_IN_BUF AS UInteger = $B000\n",
            "CONST KIT_IN_RIGHT AS UByte = $01\n",
            "CONST KIT_IN_FIRE AS UByte = $10\n",
            "CONST KIT_LIVES AS UByte = 3\n",
            "CONST KIT_NEG AS Byte = -16\n",
        ] {
            assert!(b.basic.contains(want), "{want:?} in\n{}", b.basic);
        }
        assert!(!b.c.contains("KIT_IN_LOG") && !b.basic.contains("KIT_IN_LOG"), "{}", b.c);
    }

    /// K6's request (M7.1 list): a routine named like a record, a
    /// callback or a variable is refused (kit.h would declare both).
    #[test]
    fn routine_names_do_not_clash_with_types() {
        let src = "\
;@ module scl
;@ struct scl_layer 2
;@   field x:u8 @0
;@ scl_layer(A=n:u8)
;@   clobbers AF
;@ callback scl_fn(A=n:u8)
;@ scl_fn()
;@   clobbers AF
;@ var scl_top:u8
;@ scl_top()
;@   clobbers AF
;@ scl_ok()
;@   clobbers AF
";
        let d = parse_source(src);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        let b = generate(&[Source { file: "s.asm", decls: &d, text: src }], &|_| None, &Style::kit());
        assert_eq!(b.errors.len(), 3, "{:?}", b.errors);
        assert!(b.errors[0].contains("routine scl_layer: its C name kit_scl_layer is also the record type kit_scl_layer"), "{:?}", b.errors);
        assert!(b.errors[1].contains("callback type kit_scl_fn"), "{:?}", b.errors);
        assert!(b.errors[2].contains("variable kit_scl_top"), "{:?}", b.errors);
        assert!(b.c.contains("kit_scl_ok(void)"), "{}", b.c);
    }

    /// K4's requests (M6.5 list): a `;@ var` array length may be an
    /// expression of consts, as a `;@ reserve`'s size; a var whose C name
    /// is also a record type's is an error at binding time.
    #[test]
    fn var_lengths_are_expressions_and_names_do_not_clash() {
        let src = "\
MAP_ITEMS   equ 64
;@ module map
;@ const MAP_ITEMS
;@ var map_got:u8[MAP_ITEMS/8]
;@ var map_two:u8[2][$10]
;@ struct pf_plat 4
;@   field x:u8 @0
;@ var pf_plat:pf_plat[4]
";
        let d = parse_source(src);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        let mut v = values(&[src], &HashMap::new());
        v.insert("map_got".into(), 0xB000);
        v.insert("map_two".into(), 0xB010);
        v.insert("pf_plat".into(), 0xB040);
        let b = generate(&[Source { file: "kit/map.asm", decls: &d, text: src }], &|n| v.get(n).copied(), &Style::kit());
        assert!(b.c.contains("kit_map_got[KIT_MAP_ITEMS/8]"), "{}", b.c);
        assert!(b.c.contains("kit_map_two[2][16]"), "{}", b.c);
        assert!(b.basic.contains("kit_map_got(0 TO 7)"), "{}", b.basic);
        assert_eq!(b.errors.len(), 1, "{:?}", b.errors);
        assert!(b.errors[0].contains("var pf_plat: its C name kit_pf_plat is also the record type"), "{:?}", b.errors);
    }

    /// BASIC TYPEs have the records' offsets: gaps are padding fields,
    /// array bounds are explicit (ERGONOMICS.md bug 2).
    #[test]
    fn basic_types_are_padded() {
        let b = bindings();
        assert!(b.basic.contains("    next AS kit_sprite PTR ' +5\n    _pad7 AS UByte ' +7\nEND TYPE"), "{}", b.basic);
        assert!(b.basic.contains("    score(0 TO 3) AS UByte ' +64\n"), "{}", b.basic);
        let src = ";@ struct t 16\n;@   field a:u8\n;@   field b:u16 @4\n;@   field c:u8[3] @8\n";
        let d = parse_source(src);
        let b = generate(&[Source { file: "t.asm", decls: &d, text: src }], &|_| None, &Style::kit());
        assert!(
            b.basic.contains(
                "TYPE kit_t\n    a AS UByte ' +0\n    _pad1(0 TO 2) AS UByte ' +1\n    b AS UInteger ' +4\n    _pad6(0 TO 1) AS UByte ' +6\n    c(0 TO 2) AS UByte ' +8\n    _pad11(0 TO 4) AS UByte ' +11\nEND TYPE"
            ),
            "{}",
            b.basic
        );
    }

    /// Declarations inside assembly-time IF blocks that are off are not
    /// bound (a Kit option's routines exist only when it is on).
    #[test]
    fn conditional_declarations() {
        let src = "OPT equ 0\n        IF OPT\n;@ a()\n        ELSE\n;@ b()\n        ENDIF\n        IFDEF NOPE\n;@ c()\n        ENDIF\n;@ d()\n";
        let d = parse_source(src);
        let dead = dead_lines(src, &|n| (n == "OPT").then_some(0));
        let names: Vec<String> = assembled(&d, &dead).contracts.iter().map(|c| c.name.clone()).collect();
        assert_eq!(names, ["b", "d"]);
        let dead = dead_lines(src, &|n| (n == "OPT").then_some(1));
        let names: Vec<String> = assembled(&d, &dead).contracts.iter().map(|c| c.name.clone()).collect();
        assert_eq!(names, ["a", "d"]);
    }

    /// Tables: `T[N]` variables are BASIC arrays; `at LABEL` places one at
    /// another label or EQU (ERGONOMICS F8).
    #[test]
    fn tables_are_arrays() {
        // (A var named as its record type would be both a typedef and a
        // variable in kit.h: an error, var_lengths_are_expressions_and_...)
        let src = ";@ struct spr 32\n;@   field x:u8\n;@ var sprs:spr[SLOTS] at SPR_TAB\n;@ var view:u8[4]\n;@ var raw:u8[]\n";
        let d = parse_source(src);
        assert_eq!(d.vars[0].label(), "SPR_TAB");
        let b = generate(&[Source { file: "t.asm", decls: &d, text: src }], &|n| (n == "SLOTS").then_some(8), &Style::kit());
        assert!(b.basic.contains("DECLARE EXTERN kit_sprs(0 TO 7) AS kit_spr AT \"SPR_TAB\"\n"), "{}", b.basic);
        assert!(b.basic.contains("DECLARE EXTERN kit_view(0 TO 3) AS UByte AT \"view\"\n"), "{}", b.basic);
        assert!(b.basic.contains("DECLARE EXTERN kit_raw() AS UByte AT \"raw\"\n"), "{}", b.basic);
        assert!(b.aliases.contains(&("_kit_sprs".to_string(), "SPR_TAB".to_string())));
        assert!(parse_source(";@ var x:u8 at\n").errors.len() == 1);
    }

    /// One-line docs: a routine's own entry or sentence of a shared
    /// comment block, never another routine's; "e.g." does not end a
    /// sentence (ERGONOMICS.md bug 3).
    #[test]
    fn docs_of_shared_comment_blocks() {
        let src = "\
; ---------------------------------------------------------------------
; mus_play: HL = song: start it. Clobbers AF, B, DE, HL, IX.
; mus_stop: stop (128K: the AY is muted at once). Clobbers AF, BC, DE, HL.
;@ mus_play(HL=song:ptr)
;@   clobbers AF B DE HL IX
;@ mus_stop()
;@   clobbers AF BC DE HL
mus_play:
        ret

; ---------------------------------------------------------------------
; AY output. ay_out writes ay_regs to registers 0-12. ay_silence mutes
; the chip. Clobbers AF, BC, DE, HL.
;@ ay_out()
;@   clobbers AF BC DE HL
;@ ay_silence()
;@   clobbers AF BC DE HL
ay_out: ret

; mus_external: HL = a player's per-frame routine (it writes the AY itself,
; e.g. zx-music's pt3_play): the ISR calls it instead of the kit's player;
; HL = 0 goes back to the kit's player. Clobbers AF.
;@ mus_external(HL=player:ptr)
;@   clobbers AF
mus_external: ret

; Two routines, a sentence about neither.
;@ one()
;@ two()
one: ret
";
        let d = parse_source(src);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        let b = generate(&[Source { file: "s.asm", decls: &d, text: src }], &|_| None, &Style::kit());
        for want in [
            "mus_play: HL = song: start it. */",
            "mus_stop: stop (128K: the AY is muted at once). */",
            "ay_out: ay_out writes ay_regs to registers 0-12. */",
            "ay_silence: ay_silence mutes the chip. */",
            "mus_external: HL = a player's per-frame routine (it writes the AY itself, e.g. zx-music's pt3_play): the ISR calls it instead of the kit's player; HL = 0 goes back to the kit's player. */",
            "  one */",
            "  two */",
        ] {
            assert!(b.c.contains(want), "{want}\n{}", b.c);
        }
    }
}
