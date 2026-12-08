//! Parser and type checker in one pass (declarations need types to parse:
//! typedef names, array sizes, sizeof). Builds the typed AST of one
//! translation unit; implicit conversions become explicit nodes.

use std::collections::HashMap;
use std::rc::Rc;

use crate::Diagnostic;
use crate::ast::*;
use crate::pp::{Kind, PTok, Pos, char_value, unescape};
use crate::types::*;

type R<T> = Result<T, ()>;

#[derive(Clone, Debug)]
enum Sym {
    Local(u32),
    Global(Rc<str>),
    Func(Rc<str>),
    Typedef(CType),
    EnumConst(i64),
}

#[derive(Clone, Copy, Debug)]
enum Tag {
    Struct(u32),
    Enum(u32),
}

#[derive(Default)]
struct Scope {
    names: HashMap<String, Sym>,
    tags: HashMap<String, Tag>,
}

struct FnCtx {
    name: String,
    locals: Vec<Local>,
    scopes: Vec<u32>,
    cur: u32,
    ret: CType,
    statics: u32,
    /// A variadic function's hidden last parameter (the address of the
    /// variadic arguments): its local.
    va: Option<u32>,
}

#[derive(Default, Clone, Copy)]
struct Storage {
    typedef: bool,
    static_: bool,
    extern_: bool,
}

/// An initialiser as written.
#[derive(Clone, Debug)]
enum Init {
    Expr(Expr),
    /// (designators, item)
    List(Vec<(Vec<Desig>, Init)>, Pos),
}

#[derive(Clone, Debug)]
enum Desig {
    Field(String, Pos),
    Index(i64, Pos),
}

const KEYWORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for",
    "goto", "if", "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct",
    "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "_Bool", "_Complex", "_Imaginary", "__contract",
    "__attribute__",
];

pub struct Parser<'a> {
    toks: Vec<PTok>,
    i: usize,
    pub tu: Tu,
    scopes: Vec<Scope>,
    f: Option<FnCtx>,
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    files: &'a [(String, String)],
    signed_char: bool,
    /// Types of file-scope objects and functions.
    gtypes: HashMap<String, CType>,
    eof: Pos,
    /// Index of this TU (for unique static-local names).
    tu_index: usize,
    /// Parameter names of the last function declarator (for definitions).
    param_names: Vec<(Option<String>, Pos)>,
    /// Nesting depth of expressions, statements, declarators and
    /// initialisers (bounded, so no input can overflow the stack).
    nest: u32,
    /// Statement nesting (`else if` chains nest too).
    snest: u32,
    /// What the bindings and the build know about names (diagnostics).
    pub hints: crate::Hints,
    /// The preprocessor's macro names (for "did you mean").
    pub macro_names: Vec<String>,
    /// Names reported undeclared with no better idea, and the index of
    /// their error (compile() looks for them in kit.h and asm.h).
    pub undeclared: Vec<(String, usize)>,
    /// Kit modules already named as not selected (once per module).
    absent_told: std::collections::HashSet<String>,
    /// The top operator of the last `binary()` (for the precedence
    /// warning): operator, its token, the operands' first and end tokens.
    last_top: Option<Top>,
    /// `__attribute__((noinline))` or `__noinline` in the declaration
    /// being parsed (M7.1).
    noinline_seen: bool,
    /// `__attribute__((cold))` or `__cold` in the declaration (M11).
    cold_seen: bool,
    /// `__attribute__((used))` or `__used` in the declaration (M12a).
    used_seen: bool,
    /// Names declared and resolved, in order (`None`, the default: not
    /// recorded; tools set `Some`). Never changes what is parsed.
    pub index: Option<Vec<NameEvent>>,
}

#[derive(Clone)]
struct Top {
    op: String,
    op_i: usize,
    start: usize,
    end: usize,
}

/// What a name was resolved to, for tools (the language service,
/// `crates/zx-lang`): only recorded when [`Parser::index`] is `Some`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameKind {
    /// A local or parameter: its index in the enclosing function's locals.
    Local(u32),
    /// A file-scope object (its TU-level name).
    Global(String),
    Func(String),
    /// A typedef: the type it names (as written by `types::name`) and
    /// the struct it names, if one.
    Typedef(String, Option<u32>),
    EnumConst(i64),
    /// A struct or union tag (index into `Tu::structs`).
    Struct(u32),
    /// An enum tag (index into `Tu::enums`).
    Enum(u32),
    /// A member of struct `Tu::structs[id]`.
    Field(u32),
}

/// One name the parser declared (`def`) or resolved, at its token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameEvent {
    pub name: String,
    pub pos: Pos,
    pub kind: NameKind,
    pub def: bool,
    /// The function being parsed (locals belong to it).
    pub func: Option<String>,
}

const MAX_NEST: u32 = 200;
const MAX_STMT_NEST: u32 = 600;
/// Binary operators in one chain at one nesting level.
const MAX_CHAIN: u32 = 2000;

fn is_kw(s: &str) -> bool {
    KEYWORDS.contains(&s)
}

impl<'a> Parser<'a> {
    pub fn new(toks: Vec<PTok>, files: &'a [(String, String)], signed_char: bool, tu_index: usize) -> Parser<'a> {
        let eof = toks.last().map(|t| Pos { col: t.pos.col + t.text.len() as u32, ..t.pos }).unwrap_or_default();
        Parser {
            toks,
            i: 0,
            tu: Tu::default(),
            scopes: vec![Scope::default()],
            f: None,
            errors: Vec::new(),
            warnings: Vec::new(),
            files,
            signed_char,
            gtypes: HashMap::new(),
            eof,
            tu_index,
            param_names: Vec::new(),
            nest: 0,
            snest: 0,
            hints: crate::Hints::default(),
            macro_names: Vec::new(),
            undeclared: Vec::new(),
            absent_told: Default::default(),
            last_top: None,
            noinline_seen: false,
            cold_seen: false,
            used_seen: false,
            index: None,
        }
    }

    /// The source text of tokens `a..b` (one line: as written, macros
    /// unexpanded; else the tokens).
    fn src_text(&self, a: usize, b: usize) -> String {
        let joined = || self.toks.get(a..b.min(self.toks.len())).map_or(String::new(), |t| t.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" "));
        let (Some(s), e) = (self.toks.get(a), self.toks.get(b).map_or(self.eof, |t| t.pos)) else { return joined() };
        if s.pos.file != e.file || s.pos.line != e.line || e.col <= s.pos.col {
            return joined();
        }
        let line = self.files.get(s.pos.file as usize).and_then(|f| f.1.lines().nth(s.pos.line as usize - 1));
        match line.and_then(|l| l.get(s.pos.col as usize - 1..e.col as usize - 1)) {
            Some(t) if !t.trim().is_empty() => t.trim().to_string(),
            _ => joined(),
        }
    }

    /// The identifier written at `p` (a macro's name where its expansion
    /// starts).
    fn ident_at(&self, p: Pos) -> Option<String> {
        let line = self.files.get(p.file as usize)?.1.lines().nth((p.line as usize).checked_sub(1)?)?;
        let rest = line.get(p.col as usize - 1..)?;
        let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        (!id.is_empty() && !id.as_bytes()[0].is_ascii_digit()).then_some(id)
    }

    /// The closest declared name to a misspelt one (any case; at most two
    /// edits, fewer for short names), and where it is declared.
    fn suggest(&self, n: &str) -> Option<String> {
        let mut cands: Vec<&str> = self.scopes.iter().flat_map(|s| s.names.iter().filter(|(_, v)| !matches!(v, Sym::Typedef(_))).map(|(k, _)| k.as_str())).collect();
        cands.extend(self.macro_names.iter().map(String::as_str));
        let lower = n.to_ascii_lowercase();
        let limit = if n.len() <= 4 { 1 } else { 2 };
        let mut scored: Vec<(usize, &str)> = cands
            .into_iter()
            .filter(|c| *c != n)
            .map(|c| (if c.to_ascii_lowercase() == lower { 0 } else { edit_distance(&lower, &c.to_ascii_lowercase()) + 1 }, c))
            .filter(|(d, _)| *d <= limit + 1)
            .collect();
        scored.sort();
        scored.dedup();
        let best = scored.first()?.0;
        // Equally near names: all of them (kit_in_nw: kit_in_new or kit_in_now).
        let near: Vec<&str> = scored.iter().filter(|s| s.0 == best).map(|s| s.1).take(3).collect();
        let file_of = |c: &str| {
            self.tu
                .fdecls
                .iter()
                .map(|d| (&d.name, d.pos))
                .chain(self.tu.globals.iter().map(|g| (&g.name, g.pos)))
                .find(|(x, _)| x.as_str() == c)
                .and_then(|(_, p)| self.files.get(p.file as usize))
                .map(|f| f.0.rsplit('/').next().unwrap_or(&f.0).to_string())
        };
        let files: Vec<Option<String>> = near.iter().map(|c| file_of(c)).collect();
        let names = match near.as_slice() {
            [one] => one.to_string(),
            [init @ .., last] => format!("{} or {last}", init.join(", ")),
            [] => return None,
        };
        Some(match &files[0] {
            Some(f) if f.ends_with(".h") && files.iter().all(|x| x == &files[0]) => format!("{names} ({f})"),
            _ => names,
        })
    }

    /// An undeclared name: why, when the bindings know (internal to the
    /// Kit, in a module not selected) or a near name exists.
    fn undeclared_name(&mut self, n: &str, call: bool, pos: Pos) {
        if self.hints.internal.contains(n) {
            self.err(pos, format!("{n} is internal to the Kit; games don't call it"));
            return;
        }
        if let Some(m) = self.hints.absent.get(n).cloned() {
            if self.absent_told.insert(m.clone()) {
                self.err(pos, format!("{n} is in Kit module '{m}', which ferrite-game.toml does not select: add \"{m}\" to [kit] modules"));
            }
            return;
        }
        if let Some(s) = self.suggest(n) {
            self.err(pos, format!("'{n}' undeclared: did you mean {s}?"));
            return;
        }
        self.undeclared.push((n.to_string(), self.errors.len()));
        if call {
            self.err(pos, format!("implicit declaration of function '{n}'"));
        } else {
            self.err(pos, format!("'{n}' undeclared"));
        }
    }

    // ------------------------------------------------------------ tokens

    fn peek(&self) -> Option<&PTok> {
        self.toks.get(self.i)
    }
    fn peek_at(&self, k: usize) -> Option<&PTok> {
        self.toks.get(self.i + k)
    }
    fn pos(&self) -> Pos {
        self.peek().map_or(self.eof, |t| t.pos)
    }
    fn is(&self, s: &str) -> bool {
        self.peek().is_some_and(|t| t.text == s && t.kind != Kind::Str && t.kind != Kind::Char)
    }
    fn is_at(&self, k: usize, s: &str) -> bool {
        self.peek_at(k).is_some_and(|t| t.text == s && t.kind != Kind::Str && t.kind != Kind::Char)
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.is(s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> R<()> {
        if self.eat(s) {
            return Ok(());
        }
        let found = self.peek().map_or("end of file".to_string(), |t| format!("'{}'", t.text));
        self.err(self.pos(), format!("expected '{s}', found {found}"));
        Err(())
    }
    fn ident(&mut self) -> R<(String, Pos)> {
        match self.peek() {
            Some(t) if t.kind == Kind::Ident && !is_kw(&t.text) => {
                let r = (t.text.clone(), t.pos);
                self.i += 1;
                Ok(r)
            }
            t => {
                let found = t.map_or("end of file".to_string(), |t| format!("'{}'", t.text));
                self.err(self.pos(), format!("expected an identifier, found {found}"));
                Err(())
            }
        }
    }

    fn diag(&self, p: Pos, error: bool, m: String) -> Diagnostic {
        let file = self.files.get(p.file as usize).map_or("?".to_string(), |f| f.0.clone());
        Diagnostic { file, line: p.line, col: p.col, error, message: m }
    }
    fn err(&mut self, p: Pos, m: impl Into<String>) {
        if self.errors.len() < 200 {
            let d = self.diag(p, true, m.into());
            self.errors.push(d);
        }
    }
    fn warn(&mut self, p: Pos, m: impl Into<String>) {
        let d = self.diag(p, false, m.into());
        self.warnings.push(d);
    }
    fn tname(&self, t: &CType) -> String {
        name(t, &self.tu.structs, &self.tu.enums)
    }

    /// Enter one nesting level; Err past MAX_NEST.
    fn enter(&mut self) -> R<()> {
        if self.nest >= MAX_NEST {
            self.err(self.pos(), format!("nesting is too deep (more than {MAX_NEST} levels)"));
            return Err(());
        }
        self.nest += 1;
        Ok(())
    }

    // ------------------------------------------------------------ scopes

    fn lookup(&self, n: &str) -> Option<&Sym> {
        self.scopes.iter().rev().find_map(|s| s.names.get(n))
    }
    fn lookup_tag(&self, n: &str) -> Option<Tag> {
        self.scopes.iter().rev().find_map(|s| s.tags.get(n).copied())
    }
    fn declare(&mut self, n: &str, s: Sym) {
        self.scopes.last_mut().unwrap().names.insert(n.to_string(), s);
    }
    /// Record a name for [`Parser::index`] (nothing when it is `None`).
    fn note(&mut self, name: &str, pos: Pos, kind: NameKind, def: bool) {
        if let Some(ix) = &mut self.index {
            let func = self.f.as_ref().map(|f| f.name.clone());
            ix.push(NameEvent { name: name.to_string(), pos, kind, def, func });
        }
    }
    fn typedef_kind(&self, t: &CType) -> NameKind {
        let mut plain = t.clone();
        plain.tdname = None;
        let sid = if let K::Struct(id) = t.k { Some(id) } else { None };
        NameKind::Typedef(self.tname(&plain), sid)
    }
    fn note_sym(&mut self, name: &str, pos: Pos, s: &Sym, def: bool) {
        if self.index.is_none() {
            return;
        }
        let kind = match s {
            Sym::Local(i) => NameKind::Local(*i),
            Sym::Global(n) => NameKind::Global(n.to_string()),
            Sym::Func(n) => NameKind::Func(n.to_string()),
            Sym::Typedef(t) => self.typedef_kind(t),
            Sym::EnumConst(v) => NameKind::EnumConst(*v),
        };
        self.note(name, pos, kind, def);
    }
    fn push_scope(&mut self) {
        self.scopes.push(Scope::default());
        if let Some(f) = &mut self.f {
            let parent = f.cur;
            f.scopes.push(parent);
            f.cur = f.scopes.len() as u32 - 1;
        }
    }
    fn pop_scope(&mut self) {
        self.scopes.pop();
        if let Some(f) = &mut self.f {
            f.cur = f.scopes[f.cur as usize];
        }
    }

    fn is_typedef_name(&self, t: &PTok) -> bool {
        t.kind == Kind::Ident && matches!(self.lookup(&t.text), Some(Sym::Typedef(_)))
    }

    /// Does a declaration (or type name) start here?
    fn is_typename_at(&self, k: usize) -> bool {
        let Some(t) = self.peek_at(k) else { return false };
        if t.kind != Kind::Ident {
            return false;
        }
        matches!(
            t.text.as_str(),
            "void" | "_Bool" | "char" | "short" | "int" | "long" | "signed" | "unsigned" | "struct" | "union" | "enum" | "const"
                | "volatile" | "restrict" | "typedef" | "static" | "extern" | "auto" | "register" | "inline" | "float" | "double"
                | "_Complex"
        ) || self.is_typedef_name(t)
    }

    // ------------------------------------------------------------ sizes

    pub fn size_of(&self, t: &CType) -> u32 {
        size_of(t, &self.tu.structs)
    }

    fn complete(&self, t: &CType) -> bool {
        match &t.k {
            K::Void => false,
            K::Array(e, n) => n.is_some() && self.complete(e),
            K::Struct(i) => self.tu.structs[*i as usize].complete,
            _ => true,
        }
    }

    // ------------------------------------------------------------ program

    pub fn program(&mut self) {
        while self.peek().is_some() {
            if self.eat(";") {
                continue;
            }
            let start = self.i;
            if self.external().is_err() {
                self.skip_external(start);
            }
            if self.errors.len() >= 200 {
                break;
            }
        }
    }

    fn skip_external(&mut self, start: usize) {
        if self.i == start {
            self.i += 1;
        }
        let mut depth = 0i32;
        while let Some(t) = self.peek() {
            let s = t.text.clone();
            self.i += 1;
            match s.as_str() {
                "{" => depth += 1,
                "}" => {
                    depth -= 1;
                    if depth <= 0 {
                        break;
                    }
                }
                ";" if depth <= 0 => break,
                _ => {}
            }
        }
        // Back to file scope.
        self.scopes.truncate(1);
        self.f = None;
    }

    fn external(&mut self) -> R<()> {
        let pos = self.pos();
        self.noinline_seen = false;
        self.cold_seen = false;
        self.used_seen = false;
        let (st, base) = self.declspec(true)?;
        if self.eat(";") {
            return Ok(());
        }
        loop {
            let (ty, name) = self.declarator(base.clone())?;
            let Some((name, npos)) = name else {
                self.err(pos, "a declaration needs a name");
                return Err(());
            };
            let mut contract = self.attributes()?;
            if let Some((addr, apos)) = self.at_attribute()? {
                if !st.extern_ || st.typedef || ty.func().is_some() || self.is("=") {
                    self.err(apos, "__at is for extern variables (a table at a known address)");
                } else {
                    self.tu.at.insert(name.clone(), addr);
                }
            }
            if let Some((bank, bpos)) = self.bank_attribute()? {
                if st.typedef || st.extern_ && ty.func().is_none() {
                    self.err(bpos, "__bank is for function definitions and defined variables");
                } else {
                    self.tu.bank.insert(name.clone(), bank);
                }
            }
            // `noinline` (M7.1) anywhere in the declaration, also after
            // `__at`/`__bank`.
            if let Some(c) = self.attributes()? {
                contract = Some(c);
            }
            if self.noinline_seen {
                if ty.func().is_none() || st.typedef {
                    self.err(npos, "noinline is for functions");
                } else {
                    self.tu.noinline.insert(name.clone());
                }
            }
            if self.cold_seen {
                if ty.func().is_none() || st.typedef {
                    self.err(npos, "cold is for functions");
                } else {
                    self.tu.cold.insert(name.clone());
                }
            }
            if self.used_seen {
                // (on a variable: accepted, nothing to do; unreferenced
                // globals are kept)
                if ty.func().is_some() && !st.typedef {
                    self.tu.used.insert(name.clone());
                }
            }
            if st.typedef {
                let mut t = ty.clone();
                t.tdname = Some(Rc::from(name.as_str()));
                if self.index.is_some() {
                    let k = self.typedef_kind(&t);
                    self.note(&name, npos, k, true);
                }
                self.declare(&name, Sym::Typedef(t));
            } else if let K::Func(ft) = &ty.k {
                let ft = ft.clone();
                if ft.variadic && ft.params.is_empty() {
                    self.err(npos, "a function with variable arguments needs a named parameter before '...'");
                }
                self.declare_func(&name, &ft, st.static_, npos);
                if self.is("{") {
                    if contract.is_some() {
                        self.err(npos, "__contract is for declarations of asm routines, not definitions");
                    }
                    return self.function(name, ft, st.static_, npos);
                }
                self.tu.fdecls.push(FDecl { name: name.clone(), ty: ft, internal: st.static_, contract, pos: npos });
            } else {
                if contract.is_some() {
                    self.err(npos, "__contract applies to functions");
                }
                self.global_var(&name, ty, st, npos)?;
            }
            if self.eat(",") {
                continue;
            }
            self.expect(";")?;
            return Ok(());
        }
    }

    /// `__at(address)` after an extern variable's declarator (zxc's): its
    /// address, known to the compiler (the generated kit.h puts the
    /// Kit's tables there), so `&tab[i]` folds like a cast constant.
    fn at_attribute(&mut self) -> R<Option<(u16, Pos)>> {
        if !self.is("__at") {
            return Ok(None);
        }
        let p = self.pos();
        self.i += 1;
        self.expect("(")?;
        let e = self.cond_expr()?;
        let v = self.const_int(&e, "__at's address");
        self.expect(")")?;
        if !(0..=0xFFFF).contains(&v) {
            self.err(p, format!("__at's address {v} is not 0-65535"));
            return Ok(None);
        }
        Ok(Some((v as u16, p)))
    }

    /// `__bank(n)` after a declarator (zxc's, M8): the function or
    /// variable goes into 128K RAM bank n (0-7, not 2 or 5).
    fn bank_attribute(&mut self) -> R<Option<(u8, Pos)>> {
        if !self.is("__bank") {
            return Ok(None);
        }
        let p = self.pos();
        self.i += 1;
        self.expect("(")?;
        let e = self.cond_expr()?;
        let v = self.const_int(&e, "__bank's bank");
        self.expect(")")?;
        match v {
            2 | 5 => {
                self.err(p, format!("bank {v} is always paged in on the 128K (main memory at ${}): __bank takes 0, 1, 3, 4, 6 or 7", if v == 2 { "8000" } else { "4000" }));
                Ok(None)
            }
            0..=7 => Ok(Some((v as u8, p))),
            _ => {
                self.err(p, format!("there is no bank {v}: __bank takes 0, 1, 3, 4, 6 or 7"));
                Ok(None)
            }
        }
    }

    /// `__contract("...")` and ignored `__attribute__((...))`.
    fn attributes(&mut self) -> R<Option<String>> {
        let mut contract = None;
        loop {
            if self.eat("__contract") {
                self.expect("(")?;
                let p = self.pos();
                match self.peek() {
                    Some(t) if t.kind == Kind::Str => {
                        let (bytes, _) = self.string_lit()?;
                        let mut b = bytes;
                        b.pop();
                        contract = Some(String::from_utf8_lossy(&b).into_owned());
                    }
                    _ => {
                        self.err(p, "__contract expects a string");
                        return Err(());
                    }
                }
                self.expect(")")?;
            } else if self.eat("__noinline") {
                self.noinline_seen = true;
            } else if self.eat("__cold") {
                self.cold_seen = true;
            } else if self.eat("__used") {
                self.used_seen = true;
            } else if self.eat("__attribute__") {
                self.expect("(")?;
                let mut depth = 1;
                while depth > 0 {
                    let Some(t) = self.peek() else {
                        self.err(self.eof, "unterminated __attribute__");
                        return Err(());
                    };
                    if t.text == "(" {
                        depth += 1;
                    } else if t.text == ")" {
                        depth -= 1;
                    } else if depth == 2 && (t.text == "noinline" || t.text == "__noinline__") {
                        self.noinline_seen = true;
                    } else if depth == 2 && (t.text == "cold" || t.text == "__cold__") {
                        self.cold_seen = true;
                    } else if depth == 2 && (t.text == "used" || t.text == "__used__") {
                        self.used_seen = true;
                    }
                    self.i += 1;
                }
            } else {
                return Ok(contract);
            }
        }
    }

    fn declare_func(&mut self, name: &str, ft: &Rc<FnType>, internal: bool, pos: Pos) {
        let ty = CType::new(K::Func(ft.clone()));
        if let Some(old) = self.gtypes.get(name).cloned() {
            let ok = match old.func() {
                Some(of) => !(of.proto && ft.proto) || self.same(&of.ret, &ft.ret) && of.params.len() == ft.params.len(),
                None => false,
            };
            if !ok {
                self.err(pos, format!("conflicting types for '{name}'"));
            }
            // Keep the prototype if the new declaration has none.
            if ft.proto || !old.func().is_some_and(|o| o.proto) {
                self.gtypes.insert(name.to_string(), ty);
            }
        } else {
            self.gtypes.insert(name.to_string(), ty);
        }
        let _ = internal;
        self.note(name, pos, NameKind::Func(name.to_string()), true);
        // Functions always live at file scope.
        self.scopes[0].names.insert(name.to_string(), Sym::Func(Rc::from(name)));
        if self.scopes.len() > 1 {
            self.declare(name, Sym::Func(Rc::from(name)));
        }
    }

    fn global_var(&mut self, name: &str, ty: CType, st: Storage, pos: Pos) -> R<()> {
        let init = if self.eat("=") { Some(self.initializer()?) } else { None };
        if st.extern_ && init.is_some() {
            self.warn(pos, format!("'{name}' is initialised and declared extern"));
        }
        let (ty, entries) = match init {
            Some(i) => {
                let (t, e) = self.flatten(&ty, &i, pos);
                (t, Some(e))
            }
            None => (ty, None),
        };
        if matches!(ty.k, K::Void) {
            self.err(pos, format!("variable '{name}' declared void"));
        }
        let kind = if entries.is_some() {
            GKind::Defined
        } else if st.extern_ {
            GKind::Extern
        } else {
            GKind::Tentative
        };
        if kind != GKind::Extern && !self.complete(&ty) && !ty.is_array() {
            self.err(pos, format!("'{name}' has an incomplete type"));
        }
        // Merge with an earlier declaration.
        if let Some(g) = self.tu.globals.iter_mut().find(|g| g.name == name) {
            if kind == GKind::Defined && g.kind == GKind::Defined {
                let p = pos;
                self.err(p, format!("redefinition of '{name}'"));
                return Ok(());
            }
            if kind > g.kind || (kind == g.kind && matches!(g.ty.k, K::Array(_, None))) {
                g.kind = kind;
                g.ty = ty.clone();
                if entries.is_some() {
                    g.init = entries;
                }
            }
            if st.static_ {
                g.internal = true;
            }
        } else {
            self.tu.globals.push(GVar { name: name.to_string(), ty: ty.clone(), internal: st.static_, kind, init: entries, pos });
        }
        let t = self.tu.globals.iter().find(|g| g.name == name).map(|g| g.ty.clone()).unwrap_or(ty);
        self.gtypes.insert(name.to_string(), t);
        self.note(name, pos, NameKind::Global(name.to_string()), true);
        self.declare(name, Sym::Global(Rc::from(name)));
        Ok(())
    }

    fn function(&mut self, name: String, ft: Rc<FnType>, internal: bool, pos: Pos) -> R<()> {
        if self.tu.funcs.iter().any(|f| f.name == name) {
            self.err(pos, format!("redefinition of '{name}'"));
        }
        // Parameter names: re-read from the declarator we just parsed.
        let names = std::mem::take(&mut self.param_names);
        self.f = Some(FnCtx { name: name.clone(), locals: Vec::new(), scopes: vec![0], cur: 0, ret: ft.ret.clone(), statics: 0, va: None });
        self.scopes.push(Scope::default());
        let mut params = Vec::new();
        for (i, pt) in ft.params.iter().enumerate() {
            let (pn, pp) = names.get(i).cloned().unwrap_or((None, pos));
            let Some(pn) = pn else {
                self.err(pp, "a parameter of a function definition needs a name");
                continue;
            };
            if !self.complete(pt) && !pt.is_void() {
                self.err(pp, format!("parameter '{pn}' has an incomplete type"));
            }
            let idx = self.add_local(&pn, pt.clone(), pp, Some(i as u32));
            params.push(idx);
        }
        // Variadic: the hidden last parameter, the address of the variadic
        // arguments (`va_start` reads it). The debugger shows it as `...`.
        if ft.variadic {
            let n = ft.params.len() as u32;
            let idx = self.add_local("...", CType::ptr(CType::uchar()), pos, Some(n));
            params.push(idx);
            self.f.as_mut().unwrap().va = Some(idx);
        }
        if !self.complete(&ft.ret) && !ft.ret.is_void() {
            self.err(pos, "the return type is incomplete");
        }
        let body_pos = self.pos();
        self.expect("{")?;
        let mut stmts = Vec::new();
        while !self.is("}") {
            if self.peek().is_none() {
                self.err(self.eof, "unexpected end of file in a function body");
                self.scopes.pop();
                self.f = None;
                return Err(());
            }
            stmts.push(self.stmt_recover());
        }
        let end = self.pos();
        self.i += 1;
        self.scopes.pop();
        let f = self.f.take().unwrap();
        self.tu.funcs.push(FuncDef {
            name,
            ty: ft,
            internal,
            params,
            locals: f.locals,
            scopes: f.scopes,
            body: Stmt { k: SK::Block(stmts, 0), pos: body_pos },
            pos,
            end,
        });
        Ok(())
    }

    fn add_local(&mut self, name: &str, ty: CType, pos: Pos, param: Option<u32>) -> u32 {
        let f = self.f.as_mut().unwrap();
        let scope = f.cur;
        f.locals.push(Local { name: name.to_string(), ty, scope, pos, param });
        let idx = f.locals.len() as u32 - 1;
        if self.scopes.last().unwrap().names.contains_key(name) && param.is_none() {
            let n = name.to_string();
            self.err(pos, format!("redeclaration of '{n}'"));
        }
        self.note(name, pos, NameKind::Local(idx), true);
        self.declare(name, Sym::Local(idx));
        idx
    }

    // ------------------------------------------------------------ declarations

    /// Declaration specifiers.
    fn declspec(&mut self, allow_storage: bool) -> R<(Storage, CType)> {
        let mut st = Storage::default();
        let (mut konst, mut vol) = (false, false);
        let mut base: Option<CType> = None;
        // Counts of type keywords.
        let (mut void, mut bool_, mut char_, mut short, mut int, mut long, mut signed, mut unsigned) = (0, 0, 0, 0, 0, 0, 0, 0);
        let start = self.pos();
        while let Some(t) = self.peek().cloned() {
            if t.kind != Kind::Ident {
                break;
            }
            let any_kw = void + bool_ + char_ + short + int + long + signed + unsigned > 0 || base.is_some();
            match t.text.as_str() {
                "typedef" | "static" | "extern" | "auto" | "register" => {
                    if !allow_storage {
                        self.err(t.pos, format!("'{}' is not allowed here", t.text));
                    }
                    match t.text.as_str() {
                        "typedef" => st.typedef = true,
                        "static" => st.static_ = true,
                        "extern" => st.extern_ = true,
                        _ => {}
                    }
                }
                "inline" | "restrict" => {}
                "const" => konst = true,
                "volatile" => vol = true,
                "void" => void += 1,
                "_Bool" => bool_ += 1,
                "char" => char_ += 1,
                "short" => short += 1,
                "int" => int += 1,
                "long" => long += 1,
                "signed" => signed += 1,
                "unsigned" => unsigned += 1,
                "float" | "double" => {
                    self.err(t.pos, format!("'{}' (floating point) is not supported in zxc's C: use an integer type, long (32 bits) or a fixed-point integer; zxc's BASIC has Float", t.text));
                    int += 1;
                }
                "_Complex" | "_Imaginary" => {
                    self.err(t.pos, "complex types are not supported in zxc's C (there is no floating point)");
                    int += 1;
                }
                "struct" | "union" => {
                    self.i += 1;
                    base = Some(self.struct_spec(t.text == "union", t.pos)?);
                    continue;
                }
                "enum" => {
                    self.i += 1;
                    base = Some(self.enum_spec(t.pos)?);
                    continue;
                }
                "__attribute__" | "__noinline" | "__cold" => {
                    self.attributes()?;
                    continue;
                }
                _ => {
                    if !any_kw && let Some(Sym::Typedef(ty)) = self.lookup(&t.text).cloned() {
                        if self.index.is_some() {
                            let (n, p) = (t.text.clone(), t.pos);
                            let k = self.typedef_kind(&ty);
                            self.note(&n, p, k, false);
                        }
                        base = Some(ty);
                        self.i += 1;
                        continue;
                    }
                    break;
                }
            }
            self.i += 1;
        }
        let kw = void + bool_ + char_ + short + int + long + signed + unsigned;
        let mut ty = if let Some(b) = base {
            if kw > 0 {
                self.err(start, "two or more data types in declaration specifiers");
            }
            b
        } else if kw == 0 {
            if st.typedef || st.static_ || st.extern_ || konst || vol {
                self.warn(start, "type defaults to 'int'");
                CType::int()
            } else {
                let found = self.peek().map_or("end of file".to_string(), |t| format!("'{}'", t.text));
                self.err(start, format!("expected a type, found {found}"));
                return Err(());
            }
        } else {
            let bad = |s: &mut Self| {
                s.err(start, "invalid combination of type specifiers");
            };
            if long >= 2 {
                self.err(start, "'long long' is not supported in zxc's C: long (32 bits) is the widest integer type");
            }
            if signed > 0 && unsigned > 0 {
                bad(self);
            }
            let u = unsigned > 0;
            if void > 0 {
                if kw > 1 {
                    bad(self);
                }
                CType::void()
            } else if bool_ > 0 {
                if kw > 1 {
                    bad(self);
                }
                CType::bool_()
            } else if char_ > 0 {
                if short + int + long > 0 || char_ > 1 {
                    bad(self);
                }
                if signed + unsigned == 0 {
                    CType::new(K::Int { kind: IntKind::Char, unsigned: !self.signed_char, plain: true })
                } else {
                    CType::int_of(IntKind::Char, u)
                }
            } else if short > 0 {
                if long > 0 || short > 1 || int > 1 {
                    bad(self);
                }
                CType::int_of(IntKind::Short, u)
            } else if long > 0 {
                if int > 1 {
                    bad(self);
                }
                CType::int_of(IntKind::Long, u)
            } else {
                if int > 1 {
                    bad(self);
                }
                CType::int_of(IntKind::Int, u)
            }
        };
        if konst {
            ty.konst = true;
        }
        if vol {
            ty.vol = true;
        }
        Ok((st, ty))
    }

    fn struct_spec(&mut self, union: bool, pos: Pos) -> R<CType> {
        let mut tag_pos = pos;
        let tag = if let Some(t) = self.peek().filter(|t| t.kind == Kind::Ident && !is_kw(&t.text)) {
            let n = t.text.clone();
            tag_pos = t.pos;
            self.i += 1;
            Some(n)
        } else {
            None
        };
        let kw = if union { "union" } else { "struct" };
        if !self.is("{") {
            let Some(tag) = tag else {
                self.err(pos, format!("expected '{{' or a tag after '{kw}'"));
                return Err(());
            };
            // Reference (or forward declaration).
            if let Some(Tag::Struct(id)) = self.lookup_tag(&tag) {
                self.note(&tag, tag_pos, NameKind::Struct(id), false);
                if self.tu.structs[id as usize].union != union {
                    self.err(pos, format!("'{tag}' is not a {kw}"));
                }
                return Ok(CType::new(K::Struct(id)));
            }
            let id = self.new_struct(&tag, union);
            self.note(&tag, tag_pos, NameKind::Struct(id), true);
            return Ok(CType::new(K::Struct(id)));
        }
        // Definition: reuse a forward declaration in this scope.
        let id = match &tag {
            Some(t) => match self.scopes.last().unwrap().tags.get(t).copied() {
                Some(Tag::Struct(id)) if !self.tu.structs[id as usize].complete => id,
                Some(Tag::Struct(_)) => {
                    self.err(pos, format!("redefinition of '{kw} {t}'"));
                    self.new_struct(t, union)
                }
                _ => self.new_struct(t, union),
            },
            None => self.new_struct("", union),
        };
        if let Some(t) = &tag {
            let t = t.clone();
            self.note(&t, tag_pos, NameKind::Struct(id), true);
        }
        self.expect("{")?;
        let mut members: Vec<Member> = Vec::new();
        let mut size = 0u32;
        // Bits used in the last byte by bit-fields (0: none, the next
        // field starts at `size`).
        let mut used = 0u32;
        while !self.eat("}") {
            if self.peek().is_none() {
                self.err(self.eof, format!("unterminated {kw}"));
                return Err(());
            }
            let (_, base) = self.declspec(false)?;
            loop {
                let (ty, name) = if self.is(":") { (base.clone(), None) } else { self.declarator(base.clone())? };
                if self.is(":") {
                    let cpos = self.pos();
                    self.i += 1;
                    let e = self.cond_expr()?;
                    let w = self.const_int(&e, "a bit-field width");
                    let max = if ty.is_integer() { int_bits(ty.int_kind().unwrap_or(IntKind::Int)) as i64 } else { 0 };
                    let max = if ty.is_bool() { 1 } else { max };
                    let label = name.as_ref().map_or("an unnamed bit-field".to_string(), |n| format!("bit-field '{}'", n.0));
                    if !ty.is_integer() {
                        let t = self.tname(&ty);
                        self.err(cpos, format!("{label} has the type '{t}' (a bit-field must have an integer type)"));
                    } else if w < 0 {
                        self.err(e.pos, format!("{label} has a negative width"));
                    } else if w > max {
                        let t = self.tname(&ty);
                        self.err(e.pos, format!("the width of {label} ({w}) exceeds its type '{t}' ({max} bits)"));
                    } else if w == 0 && name.is_some() {
                        self.err(e.pos, format!("{label} has zero width"));
                    }
                    let w = w.clamp(0, max.max(0)) as u32;
                    let signed = ty.is_integer() && !ty.is_unsigned() && !ty.is_bool();
                    if union {
                        if let Some((n, p)) = name
                            && w > 0
                        {
                            if members.iter().any(|m| m.name == n) {
                                self.err(p, format!("duplicate member '{n}'"));
                            }
                            let bf = BitField { bit: 0, width: w as u8, signed };
                            size = size.max(bf.unit());
                            members.push(Member { name: n, ty: ty.clone(), offset: 0, bf: Some(bf), lifted: 0 });
                        }
                    } else if w == 0 {
                        used = 0;
                    } else {
                        // SDCC's placement (see `BitField`).
                        let (offset, bit) = if w <= 8 {
                            if used > 0 && used + w <= 8 {
                                let at = (size - 1, used as u8);
                                used = (used + w) % 8;
                                at
                            } else {
                                size += 1;
                                used = w % 8;
                                (size - 1, 0)
                            }
                        } else {
                            let unit = if w <= 16 { 2 } else { 4 };
                            let at = (size, 0);
                            size += unit;
                            // Bits of the unit's last byte in use (a narrow
                            // field may share it).
                            let last = w.saturating_sub(8 * (unit - 1));
                            used = last % 8;
                            at
                        };
                        if let Some((n, p)) = name {
                            if members.iter().any(|m| m.name == n) {
                                self.err(p, format!("duplicate member '{n}'"));
                            }
                            self.note(&n, p, NameKind::Field(id), true);
                            members.push(Member { name: n, ty: ty.clone(), offset, bf: Some(BitField { bit, width: w as u8, signed }), lifted: 0 });
                        }
                    }
                    if !self.eat(",") {
                        break;
                    }
                    continue;
                }
                // An ordinary member starts after the bit-fields' bytes.
                used = 0;
                let mpos = name.as_ref().map_or(self.pos(), |n| n.1);
                match name {
                    Some((n, p)) => {
                        if !self.complete(&ty) {
                            // A flexible array member as the last member is fine.
                            if !(matches!(ty.k, K::Array(_, None)) && self.is(";")) {
                                self.err(p, format!("member '{n}' has an incomplete type"));
                            }
                        }
                        if members.iter().any(|m| m.name == n) {
                            self.err(p, format!("duplicate member '{n}'"));
                        }
                        let sz = self.size_of(&ty);
                        let offset = if union { 0 } else { size };
                        self.note(&n, p, NameKind::Field(id), true);
                        members.push(Member { name: n, ty, offset, bf: None, lifted: 0 });
                        size = if union { size.max(sz) } else { size + sz };
                    }
                    None => {
                        // Anonymous struct/union member: lift its members.
                        if let K::Struct(sid) = ty.k {
                            let inner = self.tu.structs[sid as usize].clone();
                            let base_off = if union { 0 } else { size };
                            members.push(Member { name: String::new(), ty: ty.clone(), offset: base_off, bf: None, lifted: inner.members.len() as u32 });
                            for m in inner.members {
                                if !m.name.is_empty() && members.iter().any(|x| x.name == m.name) {
                                    self.err(mpos, format!("duplicate member '{}'", m.name));
                                }
                                members.push(Member { offset: base_off + m.offset, ..m });
                            }
                            size = if union { size.max(inner.size) } else { size + inner.size };
                        } else {
                            self.err(mpos, "a member needs a name");
                        }
                    }
                }
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(";")?;
        }
        let d = &mut self.tu.structs[id as usize];
        d.members = members;
        d.size = size;
        d.complete = true;
        Ok(CType::new(K::Struct(id)))
    }

    fn new_struct(&mut self, tag: &str, union: bool) -> u32 {
        self.tu.structs.push(StructDef { name: tag.to_string(), union, complete: false, members: Vec::new(), size: 0 });
        let id = self.tu.structs.len() as u32 - 1;
        if !tag.is_empty() {
            self.scopes.last_mut().unwrap().tags.insert(tag.to_string(), Tag::Struct(id));
        }
        id
    }

    fn enum_spec(&mut self, pos: Pos) -> R<CType> {
        let tag = if let Some(t) = self.peek().filter(|t| t.kind == Kind::Ident && !is_kw(&t.text)) {
            let n = t.text.clone();
            self.i += 1;
            Some(n)
        } else {
            None
        };
        if !self.is("{") {
            let Some(tag) = tag else {
                self.err(pos, "expected '{' or a tag after 'enum'");
                return Err(());
            };
            return match self.lookup_tag(&tag) {
                Some(Tag::Enum(id)) => Ok(CType::new(K::Enum(id))),
                _ => {
                    self.err(pos, format!("unknown enum '{tag}'"));
                    Ok(CType::int())
                }
            };
        }
        self.i += 1;
        self.tu.enums.push(EnumDef { name: tag.clone().unwrap_or_default(), values: Vec::new() });
        let id = self.tu.enums.len() as u32 - 1;
        if let Some(t) = &tag {
            self.scopes.last_mut().unwrap().tags.insert(t.clone(), Tag::Enum(id));
        }
        let mut next = 0i64;
        while !self.eat("}") {
            let (n, p) = self.ident()?;
            if self.eat("=") {
                let e = self.cond_expr()?;
                next = self.const_int(&e, "an enumerator value");
            }
            if !(-32768..=65535).contains(&next) {
                self.warn(p, format!("enumerator '{n}' does not fit in an int"));
            }
            let v = wrap_int(&CType::int(), next);
            self.note(&n, p, NameKind::EnumConst(v), true);
            self.declare(&n, Sym::EnumConst(v));
            self.tu.enums[id as usize].values.push((n, v));
            next = v + 1;
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        Ok(CType::new(K::Enum(id)))
    }

    /// A declarator: returns the type and the name (None if abstract).
    /// Parameter names of the outermost function declarator are kept in
    /// `param_names` for a following definition.
    fn declarator(&mut self, ty: CType) -> R<(CType, Option<(String, Pos)>)> {
        self.enter()?;
        let r = self.declarator_inner(ty);
        self.nest -= 1;
        r
    }

    fn declarator_inner(&mut self, mut ty: CType) -> R<(CType, Option<(String, Pos)>)> {
        while self.eat("*") {
            ty = CType::ptr(ty);
            loop {
                if self.eat("const") {
                    ty.konst = true;
                } else if self.eat("volatile") {
                    ty.vol = true;
                } else if !self.eat("restrict") {
                    break;
                }
            }
        }
        // Nested declarator: `(*name)(...)`.
        if self.is("(") && !self.is_typename_at(1) && !self.is_at(1, ")") {
            let start = self.i;
            self.i += 1;
            let mut depth = 1;
            while depth > 0 {
                let Some(t) = self.peek() else {
                    self.err(self.eof, "unbalanced '(' in declarator");
                    return Err(());
                };
                if t.text == "(" {
                    depth += 1;
                } else if t.text == ")" {
                    depth -= 1;
                }
                self.i += 1;
            }
            let outer_names = std::mem::take(&mut self.param_names);
            let ty2 = self.type_suffix(ty)?;
            let after = self.i;
            let suffix_names = std::mem::replace(&mut self.param_names, outer_names);
            self.i = start + 1;
            let r = self.declarator(ty2)?;
            self.expect(")")?;
            // The innermost function declarator's names win only if the
            // nested one had none (`(*f)(int a)` names are the suffix's).
            if self.param_names.is_empty() {
                self.param_names = suffix_names;
            }
            self.i = after;
            return Ok(r);
        }
        let name = match self.peek() {
            Some(t) if t.kind == Kind::Ident && !is_kw(&t.text) => {
                let n = (t.text.clone(), t.pos);
                self.i += 1;
                Some(n)
            }
            _ => None,
        };
        let ty = self.type_suffix(ty)?;
        Ok((ty, name))
    }

    fn type_suffix(&mut self, ty: CType) -> R<CType> {
        if self.eat("(") {
            let (params, names, variadic, proto) = self.params()?;
            let ret = self.type_suffix_ret(ty)?;
            if ret.is_array() || ret.is_func() {
                self.err(self.pos(), "a function cannot return an array or a function");
            }
            self.param_names = names;
            return Ok(CType::new(K::Func(Rc::new(FnType { ret, params, variadic, proto }))));
        }
        if self.eat("[") {
            let p = self.pos();
            while self.eat("static") || self.eat("const") || self.eat("volatile") || self.eat("restrict") {}
            let n = if self.is("]") {
                None
            } else {
                let e = self.cond_expr()?;
                let n = match const_eval(&e, &self.tu.structs) {
                    Some(CVal::Int(v)) => v,
                    _ if self.f.is_some() => {
                        self.err(e.pos, "variable-length arrays are not supported in zxc's C: give the size as a constant, or allocate with malloc (<stdlib.h>)");
                        1
                    }
                    _ => self.const_int(&e, "an array size"),
                };
                if n < 0 {
                    self.err(p, "array size is negative");
                }
                Some(n.max(0) as u32)
            };
            self.expect("]")?;
            let elem = self.type_suffix(ty)?;
            if !self.complete(&elem) {
                self.err(p, "array of an incomplete type");
            }
            if elem.is_func() {
                self.err(p, "array of functions");
            }
            return Ok(CType::array(elem, n));
        }
        Ok(ty)
    }

    fn type_suffix_ret(&mut self, ty: CType) -> R<CType> {
        Ok(ty)
    }

    #[allow(clippy::type_complexity)]
    fn params(&mut self) -> R<(Vec<CType>, Vec<(Option<String>, Pos)>, bool, bool)> {
        let mut params = Vec::new();
        let mut names = Vec::new();
        if self.eat(")") {
            return Ok((params, names, false, false));
        }
        if self.is("void") && self.is_at(1, ")") {
            self.i += 2;
            return Ok((params, names, false, true));
        }
        let mut variadic = false;
        loop {
            if self.eat("...") {
                variadic = true;
                self.expect(")")?;
                break;
            }
            let p = self.pos();
            if !self.is_typename_at(0) {
                if self.peek().is_some_and(|t| t.kind == Kind::Ident) {
                    self.err(p, "old-style (K&R) parameter lists are not supported");
                } else {
                    self.err(p, "expected a parameter declaration");
                }
                return Err(());
            }
            let saved = std::mem::take(&mut self.param_names);
            let (_, base) = self.declspec(false)?;
            let (mut ty, name) = self.declarator(base)?;
            self.param_names = saved;
            // Parameter adjustments.
            ty = match &ty.k {
                K::Array(e, _) => CType::ptr((**e).clone()),
                K::Func(_) => CType::ptr(ty.clone()),
                _ => ty,
            };
            if ty.is_void() {
                self.err(p, "a parameter cannot be void");
            }
            names.push(match name {
                Some((n, np)) => (Some(n), np),
                None => (None, p),
            });
            params.push(ty);
            if self.eat(")") {
                break;
            }
            self.expect(",")?;
        }
        Ok((params, names, variadic, true))
    }

    fn type_name(&mut self) -> R<CType> {
        let (_, base) = self.declspec(false)?;
        let saved = std::mem::take(&mut self.param_names);
        let (ty, name) = self.declarator(base)?;
        self.param_names = saved;
        if let Some((n, p)) = name {
            self.err(p, format!("unexpected name '{n}' in a type name"));
        }
        Ok(ty)
    }

    // ------------------------------------------------------------ initialisers

    fn initializer(&mut self) -> R<Init> {
        self.enter()?;
        let r = self.initializer_inner();
        self.nest -= 1;
        r
    }

    fn initializer_inner(&mut self) -> R<Init> {
        if self.is("{") {
            let p = self.pos();
            self.i += 1;
            let mut items = Vec::new();
            while !self.eat("}") {
                let mut des = Vec::new();
                loop {
                    if self.eat(".") {
                        let (n, np) = self.ident()?;
                        des.push(Desig::Field(n, np));
                    } else if self.is("[") {
                        let dp = self.pos();
                        self.i += 1;
                        let e = self.cond_expr()?;
                        let v = self.const_int(&e, "an array designator");
                        if self.is("...") {
                            self.err(self.pos(), "designator ranges ([a ... b]) are not supported");
                            return Err(());
                        }
                        self.expect("]")?;
                        des.push(Desig::Index(v, dp));
                    } else {
                        break;
                    }
                }
                if !des.is_empty() {
                    self.expect("=")?;
                }
                items.push((des, self.initializer()?));
                if !self.eat(",") {
                    self.expect("}")?;
                    break;
                }
            }
            return Ok(Init::List(items, p));
        }
        Ok(Init::Expr(self.assign()?))
    }

    /// Flatten an initialiser for an object of type `ty` into scalar
    /// stores at byte offsets; completes `T x[] = ...`.
    fn flatten(&mut self, ty: &CType, init: &Init, pos: Pos) -> (CType, Vec<InitEntry>) {
        let mut out = Vec::new();
        match init {
            Init::List(items, _) => {
                if ty.is_scalar() {
                    match items.first() {
                        Some((d, _)) if !d.is_empty() => {
                            self.err(pos, "designator in the initialiser of a scalar");
                        }
                        Some((_, Init::Expr(e))) => {
                            let e = self.assign_convert(e.clone(), ty, "initialisation");
                            out.push(InitEntry { off: 0, ty: ty.unqual(), e, bf: None });
                        }
                        Some((_, l @ Init::List(..))) => {
                            let (_, v) = self.flatten(ty, l, pos);
                            out.extend(v);
                        }
                        None => out.push(InitEntry { off: 0, ty: ty.unqual(), e: self.zero(ty, pos), bf: None }),
                    }
                    if items.len() > 1 {
                        self.warn(pos, "excess elements in a scalar initialiser");
                    }
                    return (ty.clone(), out);
                }
                let mut idx = 0;
                let n = self.fill(ty, items, &mut idx, 0, &mut out, true, 0);
                if idx < items.len() {
                    self.warn(pos, "excess elements in initialiser");
                }
                let ty = match &ty.k {
                    K::Array(e, None) => {
                        let mut t = CType::array((**e).clone(), Some(n));
                        t.konst = ty.konst;
                        t.vol = ty.vol;
                        t
                    }
                    _ => ty.clone(),
                };
                (ty, out)
            }
            Init::Expr(e) => {
                if let (K::Array(el, n), EK::Str(sid)) = (&ty.k, &e.k)
                    && el.is_integer()
                    && self.size_of(el) == 1
                {
                    let bytes = self.tu.strings[*sid as usize].clone();
                    let len = n.unwrap_or(bytes.len() as u32);
                    if n.is_some_and(|n| (n as usize) < bytes.len() - 1) {
                        self.warn(e.pos, "initialiser string is longer than the array");
                    }
                    for (i, b) in bytes.iter().take(len as usize).enumerate() {
                        let x = self.num(*b as i64, (**el).clone(), e.pos);
                        out.push(InitEntry { off: i as u32, ty: (**el).clone(), e: x, bf: None });
                    }
                    let mut t = CType::array((**el).clone(), Some(len));
                    t.konst = ty.konst;
                    return (t, out);
                }
                if ty.is_array() {
                    self.err(e.pos, "an array needs a braced initialiser");
                    return (ty.clone(), out);
                }
                let e = self.assign_convert(e.clone(), ty, "initialisation");
                out.push(InitEntry { off: 0, ty: ty.unqual(), e, bf: None });
                (ty.clone(), out)
            }
        }
    }

    /// Initialise an object of type `ty` at `base` from `items[*idx..]`
    /// (C11 6.7.9): `braced` when the items are this object's own braced
    /// list, else the object's initialiser has its braces elided and ends
    /// at the first item with a designator of an outer level. The first
    /// item's designators before `dpos` were taken by outer levels (a
    /// designator list like `.a[2].x`, after which positional items go on
    /// inside `a`). Returns the number of array elements used (for
    /// incomplete arrays).
    #[allow(clippy::too_many_arguments)]
    fn fill(&mut self, ty: &CType, items: &[(Vec<Desig>, Init)], idx: &mut usize, base: u32, out: &mut Vec<InitEntry>, braced: bool, mut dpos: usize) -> u32 {
        match &ty.k {
            K::Array(el, n) => {
                let es = self.size_of(el);
                let mut i: i64 = 0;
                let mut max = 0u32;
                while *idx < items.len() {
                    let des = &items[*idx].0;
                    let designated = des.get(dpos).cloned();
                    if let Some(d) = &designated {
                        if !braced && dpos == 0 {
                            break;
                        }
                        match d {
                            Desig::Index(k, p) => {
                                if n.is_some_and(|n| *k >= n as i64) || *k < 0 {
                                    self.err(*p, format!("array index {k} in the initialiser is outside the array"));
                                    *idx += 1;
                                    dpos = 0;
                                    continue;
                                }
                                i = *k;
                            }
                            Desig::Field(_, p) => {
                                self.err(*p, "a field designator in an array initialiser");
                                *idx += 1;
                                dpos = 0;
                                continue;
                            }
                        }
                    } else if n.is_some_and(|n| i >= n as i64) {
                        if braced {
                            if let Some((_, Init::Expr(e))) = items.get(*idx) {
                                let p = e.pos;
                                self.warn(p, "excess elements in array initialiser");
                            }
                            *idx = items.len();
                        }
                        break;
                    }
                    let off = base + i as u32 * es;
                    if designated.is_some() && des.len() > dpos + 1 {
                        self.fill(el, items, idx, off, out, false, dpos + 1);
                    } else {
                        self.elem(el, None, items, idx, off, out);
                    }
                    dpos = 0;
                    i += 1;
                    max = max.max(i as u32);
                }
                max
            }
            K::Struct(sid) => {
                let d = self.tu.structs[*sid as usize].clone();
                let mut m = 0usize;
                let mut first = true;
                while *idx < items.len() {
                    let des = &items[*idx].0;
                    let designated = des.get(dpos).cloned();
                    if let Some(dd) = &designated {
                        if !braced && dpos == 0 {
                            break;
                        }
                        match dd {
                            Desig::Field(f, p) => match d.members.iter().position(|x| x.name == *f && !f.is_empty()) {
                                Some(k) => {
                                    m = k;
                                    if self.index.is_some() {
                                        self.note(f, *p, NameKind::Field(*sid), false);
                                    }
                                }
                                None => {
                                    let n = self.tname(ty);
                                    self.err(*p, format!("'{n}' has no member named '{f}'"));
                                    *idx += 1;
                                    dpos = 0;
                                    continue;
                                }
                            },
                            Desig::Index(_, p) => {
                                self.err(*p, "an array designator in a struct initialiser");
                                *idx += 1;
                                dpos = 0;
                                continue;
                            }
                        }
                        // A union holds the member named last.
                        if d.union && !first {
                            out.retain(|x| x.off < base || x.off >= base + d.size);
                        }
                    } else if d.union && !first {
                        break;
                    }
                    if m >= d.members.len() {
                        break;
                    }
                    let mem = d.members[m].clone();
                    if designated.is_some() && des.len() > dpos + 1 {
                        if mem.bf.is_some() {
                            let p = match &des[dpos + 1] {
                                Desig::Field(_, p) | Desig::Index(_, p) => *p,
                            };
                            self.err(p, "designator into a bit-field");
                            *idx += 1;
                        } else {
                            self.fill(&mem.ty, items, idx, base + mem.offset, out, false, dpos + 1);
                        }
                    } else {
                        self.elem(&mem.ty, mem.bf, items, idx, base + mem.offset, out);
                    }
                    dpos = 0;
                    m += 1 + mem.lifted as usize;
                    first = false;
                    if d.union && !braced {
                        break;
                    }
                }
                0
            }
            _ => {
                if let Some(Desig::Field(_, p) | Desig::Index(_, p)) = items[*idx].0.get(dpos) {
                    self.err(*p, "designator into a scalar");
                    *idx += 1;
                    return 1;
                }
                self.elem(ty, None, items, idx, base, out);
                1
            }
        }
    }

    /// The initialiser of one element or member (`bf`: a bit-field)
    /// whose designators, if any, are all taken: `items[*idx]` itself, or
    /// with its braces elided the items from there on.
    fn elem(&mut self, ty: &CType, bf: Option<BitField>, items: &[(Vec<Desig>, Init)], idx: &mut usize, off: u32, out: &mut Vec<InitEntry>) {
        let (des, it) = &items[*idx];
        let taken = des.len();
        let size = self.size_of(ty);
        match it {
            Init::List(sub, p) => {
                *idx += 1;
                if ty.is_scalar() {
                    let (_, v) = self.flatten(ty, it, *p);
                    out.extend(v.into_iter().map(|x| match bf {
                        Some(b) => {
                            let vt = bitfield_value_type(ty, &b);
                            let e = self.convert(x.e, &vt);
                            InitEntry { off, ty: vt, e, bf: Some(b) }
                        }
                        None => InitEntry { off: x.off + off, ..x },
                    }));
                } else {
                    // A braced initialiser sets the whole sub-object:
                    // earlier ones inside it are overridden.
                    out.retain(|x| x.off < off || x.off >= off + size);
                    let mut j = 0;
                    self.fill(ty, sub, &mut j, off, out, true, 0);
                    if j < sub.len() {
                        self.warn(*p, "excess elements in initialiser");
                    }
                }
            }
            Init::Expr(e) => {
                if ty.is_array() {
                    if let EK::Str(_) = e.k
                        && ty.base().is_some_and(|b| self.size_of(b) == 1 && b.is_integer())
                    {
                        *idx += 1;
                        out.retain(|x| x.off < off || x.off >= off + size);
                        let (_, v) = self.flatten(ty, it, e.pos);
                        out.extend(v.into_iter().map(|x| InitEntry { off: x.off + off, ..x }));
                        return;
                    }
                    let before = *idx;
                    self.fill(ty, items, idx, off, out, false, taken);
                    if *idx == before {
                        // Nothing fits (a designated item for an outer level).
                        *idx += 1;
                        self.err(e.pos, "invalid initialiser for an array");
                    }
                } else if ty.is_struct() {
                    if e.ty.is_struct() && self.same(&e.ty, ty) {
                        *idx += 1;
                        out.retain(|x| x.off < off || x.off >= off + size);
                        out.push(InitEntry { off, ty: ty.unqual(), e: e.clone(), bf: None });
                    } else {
                        let before = *idx;
                        self.fill(ty, items, idx, off, out, false, taken);
                        if *idx == before {
                            *idx += 1;
                            self.err(e.pos, "invalid initialiser for a struct");
                        }
                    }
                } else if let Some(b) = bf {
                    *idx += 1;
                    let vt = bitfield_value_type(ty, &b);
                    let e = self.assign_convert(e.clone(), &vt, "initialisation");
                    out.push(InitEntry { off, ty: vt, e, bf: Some(b) });
                } else {
                    *idx += 1;
                    let e = self.assign_convert(e.clone(), ty, "initialisation");
                    out.push(InitEntry { off, ty: ty.unqual(), e, bf: None });
                }
            }
        }
    }

    // ------------------------------------------------------------ statements

    fn stmt_recover(&mut self) -> Stmt {
        let start = self.i;
        let pos = self.pos();
        match self.stmt() {
            Ok(s) => s,
            Err(()) => {
                if self.i == start {
                    self.i += 1;
                }
                // Skip to the end of the statement.
                let mut depth = 0;
                while let Some(t) = self.peek() {
                    match t.text.as_str() {
                        "{" => depth += 1,
                        "}" if depth == 0 => break,
                        "}" => {
                            depth -= 1;
                            if depth == 0 {
                                self.i += 1;
                                break;
                            }
                        }
                        ";" if depth == 0 => {
                            self.i += 1;
                            break;
                        }
                        _ => {}
                    }
                    self.i += 1;
                }
                Stmt { k: SK::Empty, pos }
            }
        }
    }

    fn stmt(&mut self) -> R<Stmt> {
        if self.snest >= MAX_STMT_NEST {
            self.err(self.pos(), format!("statements are nested too deeply (more than {MAX_STMT_NEST} levels)"));
            return Err(());
        }
        self.snest += 1;
        let r = self.stmt_inner();
        self.snest -= 1;
        r
    }

    fn stmt_inner(&mut self) -> R<Stmt> {
        let pos = self.pos();
        let Some(t) = self.peek().cloned() else {
            self.err(self.eof, "unexpected end of file");
            return Err(());
        };
        let mk = |k| Ok(Stmt { k, pos });
        if t.kind == Kind::Ident {
            match t.text.as_str() {
                "if" => {
                    self.i += 1;
                    self.expect("(")?;
                    let c = self.expr()?;
                    let c = self.cond_value(c);
                    self.expect(")")?;
                    let a = self.stmt_recover();
                    let b = if self.eat("else") { Some(Box::new(self.stmt_recover())) } else { None };
                    return mk(SK::If(c, Box::new(a), b));
                }
                "while" => {
                    self.i += 1;
                    self.expect("(")?;
                    let c = self.expr()?;
                    let c = self.cond_value(c);
                    self.expect(")")?;
                    let b = self.stmt_recover();
                    return mk(SK::While(c, Box::new(b)));
                }
                "do" => {
                    self.i += 1;
                    let b = self.stmt_recover();
                    if !self.eat("while") {
                        self.err(self.pos(), "expected 'while' after the body of 'do'");
                        return Err(());
                    }
                    self.expect("(")?;
                    let c = self.expr()?;
                    let c = self.cond_value(c);
                    self.expect(")")?;
                    self.expect(";")?;
                    return mk(SK::DoWhile(Box::new(b), c));
                }
                "for" => {
                    self.i += 1;
                    self.expect("(")?;
                    self.push_scope();
                    let scope = self.f.as_ref().map_or(0, |f| f.cur);
                    let r = (|| -> R<Stmt> {
                        let init = if self.eat(";") {
                            None
                        } else if self.is_typename_at(0) {
                            Some(Box::new(self.declaration()?))
                        } else {
                            let ip = self.pos();
                            let e = self.expr()?;
                            self.expect(";")?;
                            Some(Box::new(Stmt { k: SK::Expr(e), pos: ip }))
                        };
                        let c = if self.is(";") {
                            None
                        } else {
                            let e = self.expr()?;
                            Some(self.cond_value(e))
                        };
                        self.expect(";")?;
                        let inc = if self.is(")") { None } else { Some(self.expr()?) };
                        self.expect(")")?;
                        let body = self.stmt_recover();
                        Ok(Stmt { k: SK::For(init, c, inc, Box::new(body), scope), pos })
                    })();
                    self.pop_scope();
                    return r;
                }
                "switch" => {
                    self.i += 1;
                    self.expect("(")?;
                    let e = self.expr()?;
                    let e = self.rvalue(e);
                    let e = if e.ty.is_integer() {
                        let t = promote(&e.ty);
                        self.convert(e, &t)
                    } else {
                        self.err(e.pos, "the switch value must be an integer");
                        e
                    };
                    self.expect(")")?;
                    let b = self.stmt_recover();
                    return mk(SK::Switch(e, Box::new(b)));
                }
                "case" => {
                    self.i += 1;
                    let e = self.cond_expr()?;
                    let v = self.const_int(&e, "a case label");
                    if self.eat("...") {
                        self.err(pos, "case ranges are not supported");
                        let _ = self.cond_expr()?;
                    }
                    self.expect(":")?;
                    let s = self.stmt_recover();
                    return mk(SK::Case(v, Box::new(s)));
                }
                "default" => {
                    self.i += 1;
                    self.expect(":")?;
                    let s = self.stmt_recover();
                    return mk(SK::Default(Box::new(s)));
                }
                "break" => {
                    self.i += 1;
                    self.expect(";")?;
                    return mk(SK::Break);
                }
                "continue" => {
                    self.i += 1;
                    self.expect(";")?;
                    return mk(SK::Continue);
                }
                "goto" => {
                    self.i += 1;
                    let (n, _) = self.ident()?;
                    self.expect(";")?;
                    return mk(SK::Goto(n));
                }
                "return" => {
                    self.i += 1;
                    let ret = self.f.as_ref().map(|f| f.ret.clone()).unwrap_or_else(CType::int);
                    if self.eat(";") {
                        if !ret.is_void() {
                            self.warn(pos, "'return' with no value in a function returning a value");
                        }
                        return mk(SK::Return(None));
                    }
                    let e = self.expr()?;
                    self.expect(";")?;
                    if ret.is_void() {
                        if !e.ty.is_void() {
                            self.err(e.pos, "'return' with a value in a void function");
                        }
                        return mk(SK::Return(Some(e)));
                    }
                    let e = self.assign_convert(e, &ret, "return");
                    return mk(SK::Return(Some(e)));
                }
                _ => {}
            }
            if !is_kw(&t.text) && self.is_at(1, ":") && !self.is_typedef_name(&t) {
                self.i += 2;
                let s = self.stmt_recover();
                return mk(SK::Label(t.text.clone(), Box::new(s)));
            }
            if self.is_typename_at(0) {
                return self.declaration();
            }
        }
        if self.eat("{") {
            self.push_scope();
            let scope = self.f.as_ref().map_or(0, |f| f.cur);
            let mut v = Vec::new();
            while !self.is("}") {
                if self.peek().is_none() {
                    self.err(self.eof, "expected '}'");
                    self.pop_scope();
                    return Err(());
                }
                v.push(self.stmt_recover());
            }
            self.i += 1;
            self.pop_scope();
            return mk(SK::Block(v, scope));
        }
        if self.eat(";") {
            return mk(SK::Empty);
        }
        let e = self.expr()?;
        self.expect(";")?;
        mk(SK::Expr(e))
    }

    /// A block-scope declaration.
    fn declaration(&mut self) -> R<Stmt> {
        let pos = self.pos();
        let (st, base) = self.declspec(true)?;
        let mut decls = Vec::new();
        if self.eat(";") {
            return Ok(Stmt { k: SK::Empty, pos });
        }
        loop {
            let (ty, name) = self.declarator(base.clone())?;
            self.param_names.clear();
            let Some((name, npos)) = name else {
                self.err(pos, "a declaration needs a name");
                return Err(());
            };
            let contract = self.attributes()?;
            if st.typedef {
                let mut t = ty.clone();
                t.tdname = Some(Rc::from(name.as_str()));
                if self.index.is_some() {
                    let k = self.typedef_kind(&t);
                    self.note(&name, npos, k, true);
                }
                self.declare(&name, Sym::Typedef(t));
            } else if let K::Func(ft) = &ty.k {
                let ft = ft.clone();
                self.declare_func(&name, &ft, st.static_, npos);
                self.tu.fdecls.push(FDecl { name, ty: ft, internal: st.static_, contract, pos: npos });
            } else if st.extern_ {
                // Refers to a file-scope object.
                if !self.tu.globals.iter().any(|g| g.name == name) {
                    self.tu.globals.push(GVar { name: name.clone(), ty: ty.clone(), internal: false, kind: GKind::Extern, init: None, pos: npos });
                    self.gtypes.insert(name.clone(), ty.clone());
                }
                self.note(&name, npos, NameKind::Global(name.clone()), true);
                self.declare(&name, Sym::Global(Rc::from(name.as_str())));
            } else if st.static_ {
                let f = self.f.as_mut().unwrap();
                f.statics += 1;
                let gname = format!("{}.{}.{}", f.name, name, f.statics);
                let init = if self.eat("=") { Some(self.initializer()?) } else { None };
                let (ty, entries) = match init {
                    Some(i) => {
                        let (t, e) = self.flatten(&ty, &i, npos);
                        (t, Some(e))
                    }
                    None => (ty, None),
                };
                if !self.complete(&ty) {
                    self.err(npos, format!("'{name}' has an incomplete type"));
                }
                let kind = if entries.is_some() { GKind::Defined } else { GKind::Tentative };
                self.tu.globals.push(GVar { name: gname.clone(), ty: ty.clone(), internal: true, kind, init: entries, pos: npos });
                self.gtypes.insert(gname.clone(), ty);
                self.note(&name, npos, NameKind::Global(gname.clone()), true);
                self.declare(&name, Sym::Global(Rc::from(gname.as_str())));
                let _ = self.tu_index;
            } else {
                if contract.is_some() {
                    self.err(npos, "__contract applies to functions");
                }
                // Declare first so the initialiser can refer to it.
                let idx = self.add_local(&name, ty.clone(), npos, None);
                let init = if self.eat("=") {
                    let i = self.initializer()?;
                    let (t, e) = self.flatten(&ty, &i, npos);
                    self.f.as_mut().unwrap().locals[idx as usize].ty = t;
                    Some(e)
                } else {
                    None
                };
                let t = self.f.as_ref().unwrap().locals[idx as usize].ty.clone();
                if !self.complete(&t) {
                    self.err(npos, format!("storage size of '{name}' is not known"));
                }
                decls.push((idx, init, npos));
            }
            if self.eat(",") {
                continue;
            }
            self.expect(";")?;
            break;
        }
        Ok(Stmt { k: SK::Decl(decls), pos })
    }

    // ------------------------------------------------------------ expressions

    fn mk(&self, k: EK, ty: CType, pos: Pos) -> Expr {
        Expr { k, ty, pos }
    }
    fn num(&self, v: i64, ty: CType, pos: Pos) -> Expr {
        let v = wrap_int(&ty, v);
        Expr { k: EK::Num(v), ty, pos }
    }
    fn zero(&self, ty: &CType, pos: Pos) -> Expr {
        let n = self.num(0, CType::int(), pos);
        Expr { k: EK::Cast(Box::new(n)), ty: ty.unqual(), pos }
    }
    /// An error placeholder.
    fn bad(&self, pos: Pos) -> Expr {
        self.num(0, CType::int(), pos)
    }

    /// Array and function designators become pointers.
    fn rvalue(&self, e: Expr) -> Expr {
        match &e.ty.k {
            K::Array(el, _) => {
                let t = CType::ptr((**el).clone());
                let p = e.pos;
                self.mk(EK::Decay(Box::new(e)), t, p)
            }
            K::Func(_) => {
                let t = CType::ptr(e.ty.clone());
                let p = e.pos;
                self.mk(EK::Decay(Box::new(e)), t, p)
            }
            _ => e,
        }
    }

    pub fn same(&self, a: &CType, b: &CType) -> bool {
        match (&a.k, &b.k) {
            (K::Void, K::Void) => true,
            (K::Int { kind: k1, unsigned: u1, plain: p1 }, K::Int { kind: k2, unsigned: u2, plain: p2 }) => k1 == k2 && u1 == u2 && p1 == p2,
            (K::Enum(x), K::Enum(y)) => x == y,
            (K::Enum(_), K::Int { kind: IntKind::Int, unsigned: false, .. }) | (K::Int { kind: IntKind::Int, unsigned: false, .. }, K::Enum(_)) => true,
            (K::Ptr(x), K::Ptr(y)) => self.same(x, y),
            (K::Array(x, n), K::Array(y, m)) => self.same(x, y) && (n == m || n.is_none() || m.is_none()),
            (K::Struct(x), K::Struct(y)) => x == y,
            (K::Func(f), K::Func(g)) => {
                self.same(&f.ret, &g.ret)
                    && (!f.proto || !g.proto || f.params.len() == g.params.len() && f.params.iter().zip(&g.params).all(|(p, q)| self.same(p, q)))
            }
            _ => false,
        }
    }

    /// Conversion (explicit cast semantics: no warnings).
    fn convert(&self, e: Expr, to: &CType) -> Expr {
        let e = self.rvalue(e);
        // Same type: no conversion (the node keeps its qualifiers, so a
        // volatile object is still read with a volatile load).
        if !to.is_void() && self.same(&e.ty, to) && !matches!(e.k, EK::Num(_)) {
            return e;
        }
        let p = e.pos;
        if let EK::Num(v) = e.k
            && to.is_integer()
        {
            return self.num(v, to.unqual(), p);
        }
        Expr { k: EK::Cast(Box::new(e)), ty: to.unqual(), pos: p }
    }

    fn is_null(&self, e: &Expr) -> bool {
        match &e.k {
            EK::Num(0) => e.ty.is_integer(),
            EK::Cast(x) => e.ty.is_ptr() && e.ty.base().is_some_and(|b| b.is_void()) && self.is_null(x),
            _ => false,
        }
    }

    /// Implicit conversion for assignment, initialisation, arguments and
    /// return, with C's checks.
    fn assign_convert(&mut self, e: Expr, to: &CType, what: &str) -> Expr {
        let e = self.rvalue(e);
        let p = e.pos;
        if to.is_struct() || e.ty.is_struct() {
            if !self.same(&e.ty, to) {
                let (a, b) = (self.tname(&e.ty), self.tname(to));
                self.err(p, format!("incompatible types in {what}: '{a}' to '{b}'"));
            }
            return Expr { ty: to.unqual(), ..e };
        }
        if e.ty.is_void() {
            self.err(p, format!("void value used in {what}"));
            return self.bad(p);
        }
        if to.is_ptr() {
            if e.ty.is_integer() && !self.is_null(&e) {
                self.warn(p, format!("{what} makes a pointer from an integer without a cast"));
            } else if e.ty.is_ptr() {
                let (a, b) = (e.ty.base().unwrap(), to.base().unwrap());
                if !a.is_void() && !b.is_void() && !self.same(&a.unqual(), &b.unqual()) {
                    let (x, y) = (self.tname(&e.ty), self.tname(to));
                    self.warn(p, format!("incompatible pointer types in {what}: '{x}' to '{y}'"));
                }
                if a.konst && !b.konst {
                    self.warn(p, format!("{what} discards 'const' from the pointed-to type"));
                }
            }
        } else if to.is_integer() && e.ty.is_ptr() && !to.is_bool() {
            self.warn(p, format!("{what} makes an integer from a pointer without a cast"));
        } else if !to.is_scalar() {
            let b = self.tname(to);
            self.err(p, format!("cannot convert to '{b}' in {what}"));
        }
        self.convert(e, to)
    }

    /// The value of a condition (scalar).
    fn cond_value(&mut self, e: Expr) -> Expr {
        let e = self.rvalue(e);
        if !e.ty.is_scalar() {
            let t = self.tname(&e.ty);
            self.err(e.pos, format!("a condition must be a scalar, not '{t}'"));
            return self.bad(e.pos);
        }
        e
    }

    fn is_lvalue(e: &Expr) -> bool {
        match &e.k {
            EK::Local(_) | EK::Global(_) | EK::Deref(_) | EK::Str(_) => true,
            EK::Member(s, _) | EK::BitField(s, ..) => Self::is_lvalue(s),
            _ => false,
        }
    }

    fn check_assignable(&mut self, e: &Expr) {
        if let Some((what, by)) = self.kit_written(e) {
            let by = if by == "?" { "the Kit".to_string() } else { by };
            self.err(e.pos, format!("{what} is set by {by}; games read it"));
        } else if matches!(e.k, EK::Num(_))
            && let Some(id) = self.ident_at(e.pos)
        {
            // A macro's value (`KIT_IN_FIRE = 5`).
            self.err(e.pos, format!("{id} is a constant"));
        } else if !Self::is_lvalue(e) || e.ty.is_array() || e.ty.is_func() {
            self.err(e.pos, "expression is not assignable");
        } else if e.ty.konst || self.has_const_member(&e.ty) {
            self.err(e.pos, "assignment of a read-only location");
        }
    }

    /// A Kit variable or record field only the Kit writes (kit.h's
    /// `#pragma zxc readonly`), and the routine that does.
    fn kit_written(&self, e: &Expr) -> Option<(String, String)> {
        if self.hints.readonly.is_empty() {
            return None;
        }
        match &e.k {
            EK::Global(n) => self.hints.readonly.get(n.as_ref()).map(|by| (n.to_string(), by.clone())),
            EK::Member(s, off) => {
                let K::Struct(id) = s.ty.k else { return None };
                let sd = self.tu.structs.get(id as usize)?;
                let m = sd.members.iter().find(|m| m.offset == *off && !m.name.is_empty() && self.same(&m.ty.unqual(), &e.ty.unqual()))?;
                self.hints.readonly.get(&format!("{}.{}", sd.name, m.name)).map(|by| (m.name.clone(), by.clone()))
            }
            _ => None,
        }
    }

    fn has_const_member(&self, t: &CType) -> bool {
        match &t.k {
            K::Struct(i) => self.tu.structs[*i as usize].members.iter().any(|m| m.ty.konst || self.has_const_member(&m.ty)),
            _ => false,
        }
    }

    fn expr(&mut self) -> R<Expr> {
        let mut e = self.assign()?;
        while self.is(",") {
            let p = self.pos();
            self.i += 1;
            let r = self.assign()?;
            let r = self.rvalue(r);
            let t = r.ty.clone();
            e = self.mk(EK::Comma(Box::new(e), Box::new(r)), t, p);
        }
        Ok(e)
    }

    fn assign(&mut self) -> R<Expr> {
        let lhs = self.cond_expr()?;
        let Some(t) = self.peek() else { return Ok(lhs) };
        let op = match t.text.as_str() {
            "=" => None,
            "+=" => Some(BOp::Add),
            "-=" => Some(BOp::Sub),
            "*=" => Some(BOp::Mul),
            "/=" => Some(BOp::Div),
            "%=" => Some(BOp::Mod),
            "&=" => Some(BOp::And),
            "|=" => Some(BOp::Or),
            "^=" => Some(BOp::Xor),
            "<<=" => Some(BOp::Shl),
            ">>=" => Some(BOp::Shr),
            _ => return Ok(lhs),
        };
        if t.kind != Kind::Punct {
            return Ok(lhs);
        }
        let pos = t.pos;
        self.i += 1;
        let rhs = self.assign()?;
        self.check_assignable(&lhs);
        let lt = lhs.ty.unqual();
        match op {
            None => {
                let r = self.assign_convert(rhs, &lt, "assignment");
                Ok(self.mk(EK::Assign(Box::new(lhs), Box::new(r)), lt, pos))
            }
            Some(op) => {
                let r = self.rvalue(rhs);
                if lt.is_ptr() && matches!(op, BOp::Add | BOp::Sub) && r.ty.is_integer() {
                    let size = self.elem_size(&lt, pos);
                    return Ok(self.mk(EK::OpAssign(OpA::Ptr(size, op == BOp::Sub), Box::new(lhs), Box::new(r), lt.clone()), lt, pos));
                }
                if !lt.is_integer() || !r.ty.is_integer() {
                    let (a, b) = (self.tname(&lt), self.tname(&r.ty));
                    self.err(pos, format!("invalid operands to a compound assignment ('{a}' and '{b}')"));
                    return Ok(self.bad(pos));
                }
                let (opt, r) = if matches!(op, BOp::Shl | BOp::Shr) {
                    let rt = promote(&r.ty);
                    (promote(&lt), self.convert(r, &rt))
                } else {
                    let c = common(&lt, &r.ty);
                    let r = self.convert(r, &c);
                    (c, r)
                };
                Ok(self.mk(EK::OpAssign(OpA::Bin(op), Box::new(lhs), Box::new(r), opt), lt, pos))
            }
        }
    }

    fn elem_size(&mut self, ptr: &CType, pos: Pos) -> u32 {
        let b = ptr.base().cloned().unwrap_or_else(CType::void);
        if !self.complete(&b) && !b.is_void() {
            let n = self.tname(&b);
            self.err(pos, format!("arithmetic on a pointer to an incomplete type '{n}'"));
        }
        self.size_of(&b).max(1)
    }

    fn cond_expr(&mut self) -> R<Expr> {
        let c = self.binary(0)?;
        if !self.is("?") {
            return Ok(c);
        }
        let pos = self.pos();
        self.i += 1;
        let c = self.cond_value(c);
        let a = self.expr()?;
        self.expect(":")?;
        let b = self.cond_expr()?;
        let (a, b) = (self.rvalue(a), self.rvalue(b));
        let ty = if a.ty.is_arith() && b.ty.is_arith() {
            common(&a.ty, &b.ty)
        } else if a.ty.is_void() && b.ty.is_void() {
            CType::void()
        } else if a.ty.is_struct() && self.same(&a.ty, &b.ty) {
            a.ty.unqual()
        } else if a.ty.is_ptr() && (b.ty.is_ptr() || self.is_null(&b)) {
            if b.ty.is_ptr() && a.ty.base().is_some_and(|x| x.is_void()) { b.ty.unqual() } else { a.ty.unqual() }
        } else if b.ty.is_ptr() && self.is_null(&a) {
            b.ty.unqual()
        } else {
            let (x, y) = (self.tname(&a.ty), self.tname(&b.ty));
            self.err(pos, format!("type mismatch in conditional expression ('{x}' and '{y}')"));
            return Ok(self.bad(pos));
        };
        let (a, b) = if ty.is_void() || ty.is_struct() { (a, b) } else { (self.convert(a, &ty), self.convert(b, &ty)) };
        Ok(self.mk(EK::Cond(Box::new(c), Box::new(a), Box::new(b)), ty, pos))
    }

    fn prec(op: &str) -> Option<u8> {
        Some(match op {
            "||" => 1,
            "&&" => 2,
            "|" => 3,
            "^" => 4,
            "&" => 5,
            "==" | "!=" => 6,
            "<" | ">" | "<=" | ">=" => 7,
            "<<" | ">>" => 8,
            "+" | "-" => 9,
            "*" | "/" | "%" => 10,
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8) -> R<Expr> {
        let start = self.i;
        let mut l = self.cast()?;
        let mut l_top: Option<Top> = None;
        let mut chain = 0;
        loop {
            chain += 1;
            if chain > MAX_CHAIN {
                self.err(self.pos(), format!("expression is too long (more than {MAX_CHAIN} operators in a row)"));
                return Err(());
            }
            let Some(t) = self.peek() else { break };
            if t.kind != Kind::Punct {
                break;
            }
            let Some(p) = Self::prec(&t.text) else { break };
            if p <= min {
                break;
            }
            let op = t.text.clone();
            let pos = t.pos;
            let op_i = self.i;
            self.i += 1;
            let r = self.binary(p)?;
            let r_top = self.last_top.take();
            if matches!(op.as_str(), "&" | "|" | "^") {
                self.precedence_warning(&op, pos, start, op_i, &l_top, &r_top);
            }
            l = self.binop(&op, l, r, pos);
            l_top = Some(Top { op, op_i, start, end: self.i });
        }
        self.last_top = l_top;
        Ok(l)
    }

    /// `k & KIT_IN_FIRE == 0` is `k & (KIT_IN_FIRE == 0)`: a comparison
    /// unbracketed beside a bit operator (gcc's -Wparentheses case).
    fn precedence_warning(&mut self, op: &str, pos: Pos, start: usize, op_i: usize, l: &Option<Top>, r: &Option<Top>) {
        let cmp = |t: &Option<Top>| t.clone().filter(|t| matches!(t.op.as_str(), "==" | "!=" | "<" | ">" | "<=" | ">="));
        if let Some(t) = cmp(r) {
            let (x, a, b) = (self.src_text(start, op_i), self.src_text(t.start, t.op_i), self.src_text(t.op_i + 1, t.end));
            let c = &t.op;
            self.warn(pos, format!("'{c}' binds tighter than '{op}': this is {x} {op} ({a} {c} {b}); write ({x} {op} {a}) {c} {b}"));
        } else if let Some(t) = cmp(l) {
            let (a, b, y) = (self.src_text(t.start, t.op_i), self.src_text(t.op_i + 1, t.end), self.src_text(op_i + 1, self.i));
            let c = &t.op;
            self.warn(pos, format!("'{c}' binds tighter than '{op}': this is ({a} {c} {b}) {op} {y}; write {a} {c} ({b} {op} {y})"));
        }
    }

    /// Build a binary operation with C's typing rules.
    fn binop(&mut self, op: &str, l: Expr, r: Expr, pos: Pos) -> Expr {
        let (l, r) = (self.rvalue(l), self.rvalue(r));
        let invalid = |s: &mut Self, l: &Expr, r: &Expr| {
            let (a, b) = (s.tname(&l.ty), s.tname(&r.ty));
            s.err(pos, format!("invalid operands to '{op}' ('{a}' and '{b}')"));
            s.bad(pos)
        };
        match op {
            "&&" | "||" => {
                if !l.ty.is_scalar() || !r.ty.is_scalar() {
                    return invalid(self, &l, &r);
                }
                let k = if op == "&&" { EK::LogAnd(Box::new(l), Box::new(r)) } else { EK::LogOr(Box::new(l), Box::new(r)) };
                self.mk(k, CType::int(), pos)
            }
            "==" | "!=" | "<" | ">" | "<=" | ">=" => {
                let c = match op {
                    "==" => COp::Eq,
                    "!=" => COp::Ne,
                    "<" => COp::Lt,
                    ">" => COp::Gt,
                    "<=" => COp::Le,
                    _ => COp::Ge,
                };
                let (l, r) = if l.ty.is_arith() && r.ty.is_arith() {
                    let t = common(&l.ty, &r.ty);
                    (self.convert(l, &t), self.convert(r, &t))
                } else if l.ty.is_ptr() && r.ty.is_ptr() {
                    let (a, b) = (l.ty.base().unwrap().unqual(), r.ty.base().unwrap().unqual());
                    if !a.is_void() && !b.is_void() && !self.same(&a, &b) {
                        self.warn(pos, "comparison of distinct pointer types");
                    }
                    let t = l.ty.unqual();
                    (l, self.convert(r, &t))
                } else if l.ty.is_ptr() && r.ty.is_integer() {
                    if !self.is_null(&r) {
                        self.warn(pos, "comparison between a pointer and an integer");
                    }
                    let t = l.ty.unqual();
                    (l, self.convert(r, &t))
                } else if r.ty.is_ptr() && l.ty.is_integer() {
                    if !self.is_null(&l) {
                        self.warn(pos, "comparison between a pointer and an integer");
                    }
                    let t = r.ty.unqual();
                    (self.convert(l, &t), r)
                } else {
                    return invalid(self, &l, &r);
                };
                self.mk(EK::Cmp(c, Box::new(l), Box::new(r)), CType::int(), pos)
            }
            "+" | "-" => {
                if l.ty.is_arith() && r.ty.is_arith() {
                    return self.arith(if op == "+" { BOp::Add } else { BOp::Sub }, l, r, pos);
                }
                if l.ty.is_ptr() && r.ty.is_integer() {
                    let size = self.elem_size(&l.ty, pos);
                    let t = l.ty.unqual();
                    let r = if op == "-" {
                        let rt = promote(&r.ty);
                        let r = self.convert(r, &rt);
                        let p = r.pos;
                        self.mk(EK::Neg(Box::new(r)), rt, p)
                    } else {
                        r
                    };
                    return self.mk(EK::PtrAdd(Box::new(l), Box::new(r), size), t, pos);
                }
                if op == "+" && l.ty.is_integer() && r.ty.is_ptr() {
                    let size = self.elem_size(&r.ty, pos);
                    let t = r.ty.unqual();
                    return self.mk(EK::PtrAdd(Box::new(r), Box::new(l), size), t, pos);
                }
                if op == "-" && l.ty.is_ptr() && r.ty.is_ptr() {
                    let (a, b) = (l.ty.base().unwrap().unqual(), r.ty.base().unwrap().unqual());
                    if !self.same(&a, &b) {
                        self.err(pos, "subtraction of pointers to different types");
                    }
                    let size = self.elem_size(&l.ty, pos);
                    return self.mk(EK::PtrDiff(Box::new(l), Box::new(r), size), CType::int(), pos);
                }
                invalid(self, &l, &r)
            }
            "*" | "/" | "%" | "&" | "|" | "^" => {
                if !l.ty.is_arith() || !r.ty.is_arith() {
                    return invalid(self, &l, &r);
                }
                let o = match op {
                    "*" => BOp::Mul,
                    "/" => BOp::Div,
                    "%" => BOp::Mod,
                    "&" => BOp::And,
                    "|" => BOp::Or,
                    _ => BOp::Xor,
                };
                self.arith(o, l, r, pos)
            }
            "<<" | ">>" => {
                if !l.ty.is_integer() || !r.ty.is_integer() {
                    return invalid(self, &l, &r);
                }
                let (lt, rt) = (promote(&l.ty), promote(&r.ty));
                let (l, r) = (self.convert(l, &lt), self.convert(r, &rt));
                let o = if op == "<<" { BOp::Shl } else { BOp::Shr };
                if let (EK::Num(a), EK::Num(b)) = (&l.k, &r.k) {
                    let v = fold_bin(o, &lt, *a, *b);
                    return self.num(v, lt, pos);
                }
                self.mk(EK::Bin(o, Box::new(l), Box::new(r)), lt, pos)
            }
            _ => unreachable!(),
        }
    }

    fn arith(&mut self, op: BOp, l: Expr, r: Expr, pos: Pos) -> Expr {
        let t = common(&l.ty, &r.ty);
        let (l, r) = (self.convert(l, &t), self.convert(r, &t));
        if let (EK::Num(a), EK::Num(b)) = (&l.k, &r.k) {
            let v = fold_bin(op, &t, *a, *b);
            return self.num(v, t, pos);
        }
        self.mk(EK::Bin(op, Box::new(l), Box::new(r)), t, pos)
    }

    fn cast(&mut self) -> R<Expr> {
        self.enter()?;
        let r = self.cast_inner();
        self.nest -= 1;
        r
    }

    fn cast_inner(&mut self) -> R<Expr> {
        if self.is("(") && self.is_typename_at(1) {
            let pos = self.pos();
            self.i += 1;
            let ty = self.type_name()?;
            self.expect(")")?;
            if self.is("{") {
                self.err(pos, "compound literals are not supported yet");
                return Err(());
            }
            let e = self.cast()?;
            let e = self.rvalue(e);
            if !ty.is_void() && !(ty.is_scalar() && e.ty.is_scalar()) {
                let (a, b) = (self.tname(&e.ty), self.tname(&ty));
                self.err(pos, format!("invalid cast from '{a}' to '{b}'"));
                return Ok(self.bad(pos));
            }
            let mut c = self.convert(e, &ty);
            c.pos = pos;
            if ty.is_void() {
                return Ok(Expr { k: EK::Cast(Box::new(c)), ty: CType::void(), pos });
            }
            // A cast result is not an lvalue.
            if Self::is_lvalue(&c) {
                c = Expr { k: EK::Cast(Box::new(c.clone())), ty: c.ty.clone(), pos };
            }
            return Ok(c);
        }
        self.unary()
    }

    fn unary(&mut self) -> R<Expr> {
        let pos = self.pos();
        let Some(t) = self.peek().cloned() else {
            self.err(self.eof, "expected an expression");
            return Err(());
        };
        if t.kind == Kind::Punct {
            match t.text.as_str() {
                "+" | "-" | "~" => {
                    self.i += 1;
                    let e = self.cast()?;
                    let e = self.rvalue(e);
                    if !e.ty.is_arith() {
                        let n = self.tname(&e.ty);
                        self.err(pos, format!("invalid operand to unary '{}' ('{n}')", t.text));
                        return Ok(self.bad(pos));
                    }
                    let pt = promote(&e.ty);
                    let e = self.convert(e, &pt);
                    if t.text == "+" {
                        return Ok(e);
                    }
                    if let EK::Num(v) = e.k {
                        let r = if t.text == "-" { v.wrapping_neg() } else { !v };
                        return Ok(self.num(r, pt, pos));
                    }
                    let k = if t.text == "-" { EK::Neg(Box::new(e)) } else { EK::BitNot(Box::new(e)) };
                    return Ok(self.mk(k, pt, pos));
                }
                "!" => {
                    self.i += 1;
                    let e = self.cast()?;
                    let e = self.cond_value(e);
                    if let EK::Num(v) = e.k {
                        return Ok(self.num((v == 0) as i64, CType::int(), pos));
                    }
                    return Ok(self.mk(EK::Not(Box::new(e)), CType::int(), pos));
                }
                "*" => {
                    self.i += 1;
                    let e = self.cast()?;
                    return Ok(self.deref(e, pos));
                }
                "&" => {
                    self.i += 1;
                    let e = self.cast()?;
                    return Ok(self.addr_of(e, pos));
                }
                "++" | "--" => {
                    self.i += 1;
                    let e = self.unary()?;
                    return Ok(self.incdec(e, true, t.text == "++", pos));
                }
                _ => {}
            }
        }
        if t.kind == Kind::Ident && t.text == "sizeof" {
            self.i += 1;
            let ty = if self.is("(") && self.is_typename_at(1) {
                self.i += 1;
                let ty = self.type_name()?;
                self.expect(")")?;
                ty
            } else {
                let e = self.unary()?;
                if let EK::BitField(..) = e.k {
                    self.err(pos, "sizeof applied to a bit-field");
                }
                e.ty
            };
            if !self.complete(&ty) && !ty.is_void() || ty.is_func() {
                let n = self.tname(&ty);
                self.err(pos, format!("sizeof of an incomplete type '{n}'"));
            }
            let n = self.size_of(&ty);
            return Ok(self.num(n as i64, CType::uint(), pos));
        }
        self.postfix()
    }

    fn deref(&mut self, e: Expr, pos: Pos) -> Expr {
        let e = self.rvalue(e);
        match &e.ty.k {
            K::Ptr(b) => {
                let b = (**b).clone();
                if b.is_void() {
                    self.err(pos, "dereferencing a 'void *' pointer");
                    return self.bad(pos);
                }
                // *f for a function pointer is the function again.
                if b.is_func() {
                    return e;
                }
                self.mk(EK::Deref(Box::new(e)), b, pos)
            }
            _ => {
                let n = self.tname(&e.ty);
                self.err(pos, format!("indirection requires a pointer operand ('{n}' invalid)"));
                self.bad(pos)
            }
        }
    }

    fn addr_of(&mut self, e: Expr, pos: Pos) -> Expr {
        if e.ty.is_func() {
            return self.rvalue(e);
        }
        if let EK::Deref(p) = e.k {
            let t = CType::ptr(e.ty.clone());
            return Expr { k: p.k, ty: t, pos };
        }
        if !Self::is_lvalue(&e) {
            self.err(pos, "cannot take the address of an rvalue");
            return self.bad(pos);
        }
        if let EK::BitField(..) = e.k {
            self.err(pos, "cannot take the address of a bit-field");
            return self.bad(pos);
        }
        let t = CType::ptr(e.ty.clone());
        self.mk(EK::Addr(Box::new(e)), t, pos)
    }

    fn incdec(&mut self, e: Expr, pre: bool, inc: bool, pos: Pos) -> Expr {
        self.check_assignable(&e);
        let delta = if e.ty.is_ptr() {
            self.elem_size(&e.ty, pos) as i64
        } else if e.ty.is_integer() {
            1
        } else {
            let n = self.tname(&e.ty);
            self.err(pos, format!("cannot increment or decrement '{n}'"));
            return self.bad(pos);
        };
        let t = e.ty.unqual();
        self.mk(EK::IncDec { pre, delta: if inc { delta } else { -delta }, e: Box::new(e) }, t, pos)
    }

    fn postfix(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        loop {
            let pos = self.pos();
            if self.eat("[") {
                let idx = self.expr()?;
                self.expect("]")?;
                let sum = self.binop("+", e, idx, pos);
                if !sum.ty.is_ptr() {
                    self.err(pos, "subscripted value is not an array or pointer");
                    e = self.bad(pos);
                    continue;
                }
                e = self.deref(sum, pos);
            } else if self.eat("(") {
                // Calls are located at the callee (its name, usually).
                let p = e.pos;
                e = self.call(e, p)?;
            } else if self.is(".") || self.is("->") {
                let arrow = self.is("->");
                self.i += 1;
                let (m, mpos) = self.ident()?;
                let base = if arrow { self.deref(e, pos) } else { e };
                e = self.member(base, &m, mpos);
            } else if self.is("++") || self.is("--") {
                let inc = self.is("++");
                self.i += 1;
                e = self.incdec(e, false, inc, pos);
            } else {
                return Ok(e);
            }
        }
    }

    fn member(&mut self, base: Expr, m: &str, pos: Pos) -> Expr {
        let K::Struct(id) = base.ty.k else {
            let n = self.tname(&base.ty);
            self.err(pos, format!("request for member '{m}' in something that is not a struct or union ('{n}')"));
            return self.bad(pos);
        };
        let d = &self.tu.structs[id as usize];
        if !d.complete {
            let n = self.tname(&base.ty);
            self.err(pos, format!("'{n}' is incomplete"));
            return self.bad(pos);
        }
        let Some(mem) = d.members.iter().find(|x| x.name == m).cloned() else {
            let n = self.tname(&base.ty);
            self.err(pos, format!("'{n}' has no member named '{m}'"));
            return self.bad(pos);
        };
        self.note(m, pos, NameKind::Field(id), false);
        if let Some(bf) = mem.bf {
            let mut ty = bitfield_value_type(&mem.ty, &bf);
            ty.konst = mem.ty.konst || base.ty.konst;
            ty.vol = mem.ty.vol || base.ty.vol;
            return self.mk(EK::BitField(Box::new(base), mem.offset, bf), ty, pos);
        }
        let mut ty = mem.ty.clone();
        ty.konst |= base.ty.konst;
        ty.vol |= base.ty.vol;
        self.mk(EK::Member(Box::new(base), mem.offset), ty, pos)
    }

    fn call(&mut self, callee: Expr, pos: Pos) -> R<Expr> {
        let mut args = Vec::new();
        if !self.eat(")") {
            loop {
                args.push(self.assign()?);
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        // Builtins.
        if let EK::Func(n) = &callee.k
            && let Some(b) = builtin(n)
        {
            return Ok(self.builtin_call(b, args, pos));
        }
        if let EK::Func(n) = &callee.k
            && n.as_ref() == "__builtin_va_start"
        {
            return Ok(self.va_start(args, pos));
        }
        let callee_name = match &callee.k {
            EK::Func(n) => Some(n.to_string()),
            _ => None,
        };
        let callee = self.rvalue(callee);
        let Some(ft) = callee.ty.func().cloned() else {
            let n = self.tname(&callee.ty);
            self.err(pos, format!("called object of type '{n}' is not a function"));
            return Ok(self.bad(pos));
        };
        // A `__contract` routine's trailing extra outputs may be left out:
        // as if 0 were passed (the output is not stored).
        if ft.proto
            && args.len() < ft.params.len()
            && let Some(outs) = callee_name.as_deref().map(|n| self.optional_outs(n, ft.params.len()))
            && ft.params.len() - args.len() <= outs
        {
            let given = args.len();
            for pt in &ft.params[given..] {
                args.push(self.zero(pt, pos));
            }
        }
        if ft.proto && (args.len() < ft.params.len() || (args.len() > ft.params.len() && !ft.variadic)) {
            let n = args.len();
            let given = if n == 1 { "1 argument given".to_string() } else { format!("{n} arguments given") };
            let mut m = match &callee_name {
                Some(c) => format!("{c}: {given}, {} expected", ft.params.len()),
                None => format!("wrong number of arguments: {n} given, {} expected", ft.params.len()),
            };
            if let Some(d) = callee_name.as_deref().and_then(|c| self.decl_line(c)) {
                m += &format!("\n  note: {d}");
            }
            self.err(pos, m);
            return Ok(self.bad(pos));
        }
        // A Kit routine (a `__contract` callee): its parameters have names,
        // so the checks can name them; constants are checked against the
        // parameter's range and the contract's `requires`.
        let contract = callee_name.as_deref().and_then(|c| self.contract_of(c));
        let mut consts: Vec<(String, i64)> = Vec::new();
        let mut conv = Vec::new();
        for (i, a) in args.into_iter().enumerate() {
            let c = match ft.params.get(i) {
                Some(pt) if ft.proto && contract.is_some() => {
                    let k = contract.as_ref().unwrap();
                    let pname = k.inputs.iter().chain(k.extra_outputs()).nth(i).map_or_else(|| format!("argument {}", i + 1), |p| p.name.clone());
                    let callee = callee_name.clone().unwrap_or_default();
                    self.contract_arg(a, pt, &callee, &pname, &mut consts)
                }
                Some(pt) if ft.proto => self.assign_convert(a, pt, "argument passing"),
                _ => {
                    let a = self.rvalue(a);
                    if a.ty.is_void() {
                        self.err(a.pos, "void value used as an argument");
                    }
                    if a.ty.is_integer() {
                        let t = promote(&a.ty);
                        self.convert(a, &t)
                    } else {
                        a
                    }
                }
            };
            conv.push(c);
        }
        if let Some(k) = &contract {
            let name = callee_name.clone().unwrap_or_default();
            for b in zxc_contract::broken_requires(k, &|n| consts.iter().find(|c| c.0 == n).map(|c| c.1)) {
                self.err(pos, format!("{name} {b}"));
            }
        }
        if !self.complete(&ft.ret) && !ft.ret.is_void() {
            self.err(pos, "calling a function with an incomplete return type");
        }
        let rt = ft.ret.unqual();
        Ok(self.mk(EK::Call(Box::new(callee), conv, ft), rt, pos))
    }

    /// The `__contract` of a declared function.
    fn contract_of(&self, name: &str) -> Option<zxc_contract::Contract> {
        let text = self.tu.fdecls.iter().rev().find(|d| d.name == name)?.contract.as_deref()?;
        zxc_contract::parse_one(text).ok()
    }

    /// Where `name` is declared and its declaration's first line
    /// (`kit.h:181: kit_sprite *kit_spr_set(uint8_t slot, ...)`).
    fn decl_line(&self, name: &str) -> Option<String> {
        let p = self.tu.fdecls.iter().rev().find(|d| d.name == name).map(|d| d.pos).or_else(|| self.tu.funcs.iter().find(|f| f.name == name).map(|f| f.pos))?;
        let (path, text) = self.files.get(p.file as usize)?;
        let line = text.lines().nth((p.line as usize).checked_sub(1)?)?.trim();
        let line = line.split(['{', ';']).next().unwrap_or(line).trim();
        Some(format!("{}:{}: {line}", path.rsplit('/').next().unwrap_or(path), p.line))
    }

    /// One argument of a contract callee: an integer where an address is
    /// wanted (or the reverse) is an error naming the parameter, a
    /// constant that does not fit a byte parameter a warning; constants
    /// are noted for the `requires` check.
    fn contract_arg(&mut self, a: Expr, pt: &CType, callee: &str, pname: &str, consts: &mut Vec<(String, i64)>) -> Expr {
        let a = self.rvalue(a);
        let p = a.pos;
        let value = match const_eval(&a, &self.tu.structs) {
            Some(CVal::Int(v)) if a.ty.is_integer() => Some(v),
            _ => None,
        };
        if pt.is_ptr() && a.ty.is_integer() && !self.is_null(&a) {
            let (t, x) = (self.tname(pt), self.src_text_at(p));
            self.err(p, format!("{callee}: {pname} is an address ({t}), and {x} is an integer"));
            return self.convert(a, pt);
        }
        if pt.is_integer() && !pt.is_bool() && a.ty.is_ptr() {
            let (t, x) = (self.tname(pt), self.src_text_at(p));
            self.err(p, format!("{callee}: {pname} is a number ({t}), and {x} is an address"));
            return self.convert(a, pt);
        }
        if let Some(v) = value {
            consts.push((pname.to_string(), v));
            let size = self.size_of(pt);
            if pt.is_integer() && !pt.is_bool() && size == 1 {
                let signed = !pt.is_unsigned();
                let (lo, hi) = if signed { (-128, 127) } else { (0, 255) };
                if v < lo || v > hi {
                    let t = self.tname(pt);
                    let becomes = if signed { v as i8 as i64 } else { v as u8 as i64 };
                    self.warn(p, format!("{v} does not fit {pname} ({t}, {lo}-{hi}): it becomes {becomes}"));
                }
            }
        }
        self.assign_convert(a, pt, &format!("argument passing ({callee}: {pname})"))
    }

    /// The source text of the expression starting at `p` (to the next
    /// `,` or `)` at its depth): for messages.
    fn src_text_at(&self, p: Pos) -> String {
        let Some(a) = self.toks.iter().position(|t| t.pos == p) else { return "it".into() };
        let mut depth = 0i32;
        let mut b = a;
        while let Some(t) = self.toks.get(b) {
            if t.kind == Kind::Punct {
                match t.text.as_str() {
                    "(" | "[" => depth += 1,
                    ")" | "]" if depth == 0 => break,
                    ")" | "]" => depth -= 1,
                    "," if depth == 0 => break,
                    _ => {}
                }
            }
            b += 1;
        }
        self.src_text(a, b)
    }

    /// How many trailing parameters of `name` (with `params` parameters)
    /// are extra outputs of its `__contract` (0 when it has none).
    fn optional_outs(&self, name: &str, params: usize) -> usize {
        let Some(text) = self.tu.fdecls.iter().rev().find(|d| d.name == name).and_then(|d| d.contract.as_deref()) else { return 0 };
        let Ok(k) = zxc_contract::parse_one(text) else { return 0 };
        let extra = k.extra_outputs().len();
        if k.inputs.len() + extra == params { extra } else { 0 }
    }

    /// `__builtin_va_start(last)` (stdarg.h's `va_start(ap, last)` assigns
    /// it to `ap`): the address of the variadic arguments.
    fn va_start(&mut self, args: Vec<Expr>, pos: Pos) -> Expr {
        let ty = CType::ptr(CType::uchar());
        let Some(f) = &self.f else {
            self.err(pos, "va_start outside a function");
            return self.bad(pos);
        };
        if f.va.is_none() {
            self.err(pos, "va_start used in a function without variable arguments");
            return self.bad(pos);
        }
        let last = f.locals.iter().rfind(|l| l.param.is_some() && l.name != "...").map(|l| l.name.clone());
        match args.as_slice() {
            [Expr { k: EK::Local(i), .. }] if f.locals.get(*i as usize).map(|l| &l.name) == last.as_ref() => {}
            [a] => {
                let p = a.pos;
                self.warn(p, "the second argument of va_start is not the last named parameter");
            }
            _ => self.err(pos, "va_start takes a va_list and the last named parameter"),
        }
        self.mk(EK::VaStart, ty, pos)
    }

    /// `__builtin_va_arg(ap, type)` (stdarg.h's `va_arg`): after the name.
    fn va_arg(&mut self, pos: Pos) -> R<Expr> {
        self.expect("(")?;
        let ap = self.assign()?;
        self.expect(",")?;
        let ty = self.type_name()?;
        self.expect(")")?;
        if !ap.ty.is_ptr() || !Self::is_lvalue(&ap) {
            self.err(ap.pos, "va_arg needs a va_list variable");
            return Ok(self.bad(pos));
        }
        if ty.is_void() || ty.is_array() || ty.is_func() || !self.complete(&ty) {
            let n = self.tname(&ty);
            self.err(pos, format!("va_arg cannot read a '{n}'"));
            return Ok(self.bad(pos));
        }
        if ty.is_integer() && size_of(&promote(&ty), &self.tu.structs) != self.size_of(&ty) {
            let (n, p) = (self.tname(&ty), self.tname(&promote(&ty)));
            self.warn(pos, format!("'{n}' is promoted to '{p}' when passed through '...': va_arg reads a '{p}'"));
        }
        let t = ty.unqual();
        Ok(self.mk(EK::VaArg(Box::new(ap), t.clone()), t, pos))
    }

    fn builtin_call(&mut self, b: Builtin, args: Vec<Expr>, pos: Pos) -> Expr {
        let n = match b {
            Builtin::MemCpy | Builtin::MemSet => 3,
            Builtin::In => 1,
            Builtin::Out => 2,
            _ => 0,
        };
        if args.len() != n {
            self.err(pos, format!("this builtin takes {n} argument(s), {} given", args.len()));
            return self.bad(pos);
        }
        let vp = CType::ptr(CType::void());
        let (tys, ret): (Vec<CType>, CType) = match b {
            Builtin::MemCpy => (vec![vp.clone(), CType::ptr(CType { konst: true, ..CType::void() }), CType::uint()], vp),
            Builtin::MemSet => (vec![vp.clone(), CType::uchar(), CType::uint()], vp),
            Builtin::In => (vec![CType::uint()], CType::uchar()),
            Builtin::Out => (vec![CType::uint(), CType::uchar()], CType::void()),
            _ => (vec![], CType::void()),
        };
        let mut conv = Vec::new();
        for (a, t) in args.into_iter().zip(&tys) {
            let a = self.rvalue(a);
            // memset's value and port bytes convert silently.
            let c = if t.is_integer() { self.convert(a, t) } else { self.assign_convert(a, t, "argument passing") };
            conv.push(c);
        }
        self.mk(EK::Builtin(b, conv), ret, pos)
    }

    fn string_lit(&mut self) -> R<(Vec<u8>, Pos)> {
        let pos = self.pos();
        let mut bytes = Vec::new();
        while let Some(t) = self.peek().filter(|t| t.kind == Kind::Str).cloned() {
            self.i += 1;
            if !t.text.starts_with('"') {
                self.err(t.pos, "wide and Unicode string literals are not supported");
                continue;
            }
            match unescape(quoted_inner(&t.text)) {
                Some(b) => bytes.extend(b),
                None => self.err(t.pos, "bad escape sequence in a string"),
            }
        }
        bytes.push(0);
        Ok((bytes, pos))
    }

    fn primary(&mut self) -> R<Expr> {
        let pos = self.pos();
        let Some(t) = self.peek().cloned() else {
            self.err(self.eof, "expected an expression");
            return Err(());
        };
        match t.kind {
            Kind::Num => {
                self.i += 1;
                match int_const(&t.text) {
                    Ok((v, ty)) => Ok(self.num(v, ty, pos)),
                    Err(m) => {
                        self.err(pos, m);
                        Ok(self.bad(pos))
                    }
                }
            }
            Kind::Char => {
                self.i += 1;
                if !t.text.starts_with('\'') {
                    self.err(pos, "wide character constants are not supported");
                    return Ok(self.bad(pos));
                }
                match char_value(&t.text) {
                    Some(v) => {
                        let v = if t.text.len() > 2 && unescape(quoted_inner(&t.text)).is_some_and(|b| b.len() == 1) {
                            // A plain char's value (signed or not).
                            if self.signed_char { v as u8 as i8 as i64 } else { v & 0xFF }
                        } else {
                            self.warn(pos, "multi-character character constant");
                            v
                        };
                        Ok(self.num(v, CType::int(), pos))
                    }
                    None => {
                        self.err(pos, "bad character constant");
                        Ok(self.bad(pos))
                    }
                }
            }
            Kind::Str => {
                let (bytes, _) = self.string_lit()?;
                let n = bytes.len() as u32;
                let id = match self.tu.strings.iter().position(|s| *s == bytes) {
                    Some(i) => i as u32,
                    None => {
                        self.tu.strings.push(bytes);
                        self.tu.strings.len() as u32 - 1
                    }
                };
                let ch = CType::new(K::Int { kind: IntKind::Char, unsigned: !self.signed_char, plain: true });
                Ok(self.mk(EK::Str(id), CType::array(ch, Some(n)), pos))
            }
            Kind::Punct if t.text == "(" => {
                self.i += 1;
                if self.is("{") {
                    self.err(pos, "statement expressions are not supported");
                    return Err(());
                }
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            Kind::Ident if t.text == "__builtin_va_arg" => {
                self.i += 1;
                self.va_arg(pos)
            }
            Kind::Ident if !is_kw(&t.text) => {
                self.i += 1;
                if self.index.is_some()
                    && let Some(s) = self.lookup(&t.text).cloned()
                {
                    let n = t.text.clone();
                    self.note_sym(&n, pos, &s, false);
                }
                match self.lookup(&t.text).cloned() {
                    Some(Sym::Local(i)) => {
                        let ty = self.f.as_ref().unwrap().locals[i as usize].ty.clone();
                        Ok(self.mk(EK::Local(i), ty, pos))
                    }
                    Some(Sym::Global(n)) => {
                        let ty = self.gtypes.get(n.as_ref()).cloned().unwrap_or_else(CType::int);
                        Ok(self.mk(EK::Global(n), ty, pos))
                    }
                    Some(Sym::Func(n)) => {
                        let ty = self.gtypes.get(n.as_ref()).cloned().unwrap_or_else(CType::int);
                        Ok(self.mk(EK::Func(n), ty, pos))
                    }
                    Some(Sym::EnumConst(v)) => Ok(self.num(v, CType::int(), pos)),
                    Some(Sym::Typedef(_)) => {
                        self.err(pos, format!("unexpected type name '{}'", t.text));
                        Err(())
                    }
                    None => {
                        if builtin(&t.text).is_some() || t.text == "__builtin_va_start" {
                            return Ok(self.mk(EK::Func(Rc::from(t.text.as_str())), CType::int(), pos));
                        }
                        let call = self.is("(");
                        self.undeclared_name(&t.text, call, pos);
                        if call {
                            // As an unprototyped `int f()`: the call is not
                            // a second error.
                            let ft = FnType { ret: CType::int(), params: Vec::new(), variadic: false, proto: false };
                            return Ok(self.mk(EK::Func(Rc::from(t.text.as_str())), CType::new(K::Func(Rc::new(ft))), pos));
                        }
                        Ok(self.bad(pos))
                    }
                }
            }
            _ => {
                self.err(pos, format!("expected an expression, found '{}'", t.text));
                Err(())
            }
        }
    }

    // ------------------------------------------------------------ constants

    /// An integer constant expression (0 after an error).
    fn const_int(&mut self, e: &Expr, what: &str) -> i64 {
        match const_eval(e, &self.tu.structs) {
            Some(CVal::Int(v)) => v,
            _ => {
                self.err(e.pos, format!("{what} must be an integer constant expression"));
                0
            }
        }
    }
}

/// Levenshtein distance (for "did you mean").
fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (row[j] + 1).min(row[j - 1] + 1).min(prev + usize::from(a[i - 1] != b[j - 1]));
            prev = cur;
        }
    }
    row[b.len()]
}

/// The text between the quotes of a (possibly unterminated) literal.
fn quoted_inner(t: &str) -> &str {
    let s = &t[1.min(t.len())..];
    match (t.chars().next(), s.chars().last()) {
        (Some(q), Some(l)) if q == l && !s.is_empty() => &s[..s.len() - 1],
        _ => s,
    }
}

fn builtin(n: &str) -> Option<Builtin> {
    Some(match n {
        "__builtin_memcpy" => Builtin::MemCpy,
        "__builtin_memset" => Builtin::MemSet,
        "__builtin_in" => Builtin::In,
        "__builtin_out" => Builtin::Out,
        "__builtin_halt" => Builtin::Halt,
        "__builtin_di" => Builtin::Di,
        "__builtin_ei" => Builtin::Ei,
        _ => return None,
    })
}

/// An integer constant: value and type (int = 16 bits).
pub fn int_const(text: &str) -> Result<(i64, CType), String> {
    let lower = text.to_ascii_lowercase();
    let hex = lower.starts_with("0x");
    if lower.contains('.') || (!hex && lower.contains('e')) || (hex && lower.contains('p')) {
        return Err("floating-point constants are not supported in zxc's C (there is no float type): use an integer, or a scaled one (35 tenths for 3.5)".into());
    }
    let digits_end = lower.trim_end_matches(['u', 'l']).len();
    let suffix = &lower[digits_end..];
    let (u, l) = match suffix {
        "" => (false, false),
        "u" => (true, false),
        "l" => (false, true),
        "ul" | "lu" => (true, true),
        "ll" | "ull" | "llu" => return Err("'long long' constants are not supported in zxc's C: use the L suffix (long, 32 bits)".into()),
        _ => return Err(format!("bad integer suffix '{suffix}'")),
    };
    let d = &lower[..digits_end];
    let (radix, body) = if let Some(h) = d.strip_prefix("0x") {
        (16, h)
    } else if let Some(b) = d.strip_prefix("0b") {
        (2, b)
    } else if d.len() > 1 && d.starts_with('0') {
        (8, &d[1..])
    } else {
        (10, d)
    };
    let v = u64::from_str_radix(body, radix).map_err(|_| format!("bad integer constant '{text}'"))?;
    if v > 0xFFFF_FFFF {
        return Err(format!("integer constant '{text}' is too large (the largest type is 32 bits)"));
    }
    let dec = radix == 10;
    let ty = if !u && !l {
        if v <= 0x7FFF {
            CType::int()
        } else if !dec && v <= 0xFFFF {
            CType::uint()
        } else if v <= 0x7FFF_FFFF {
            CType::long()
        } else {
            CType::ulong()
        }
    } else if u && !l {
        if v <= 0xFFFF { CType::uint() } else { CType::ulong() }
    } else if !u {
        if v <= 0x7FFF_FFFF { CType::long() } else { CType::ulong() }
    } else {
        CType::ulong()
    };
    let v = wrap_int(&ty, v as i64);
    Ok((v, ty))
}

/// Constant folding of an integer operation in type `t` (same rules as
/// the IR: wrapping, defined division by zero).
pub fn fold_bin(op: BOp, t: &CType, a: i64, b: i64) -> i64 {
    let ir = t.ir().unwrap_or(zxc_ir::Ty::I16);
    let iop = match op {
        BOp::Add => zxc_ir::BinOp::Add,
        BOp::Sub => zxc_ir::BinOp::Sub,
        BOp::Mul => zxc_ir::BinOp::Mul,
        BOp::Div => {
            if t.is_unsigned() {
                zxc_ir::BinOp::UDiv
            } else {
                zxc_ir::BinOp::SDiv
            }
        }
        BOp::Mod => {
            if t.is_unsigned() {
                zxc_ir::BinOp::URem
            } else {
                zxc_ir::BinOp::SRem
            }
        }
        BOp::And => zxc_ir::BinOp::And,
        BOp::Or => zxc_ir::BinOp::Or,
        BOp::Xor => zxc_ir::BinOp::Xor,
        BOp::Shl => zxc_ir::BinOp::Shl,
        BOp::Shr => {
            if t.is_unsigned() {
                zxc_ir::BinOp::LShr
            } else {
                zxc_ir::BinOp::AShr
            }
        }
    };
    // Shift counts are unsigned; a negative count is a huge one.
    let b = if matches!(op, BOp::Shl | BOp::Shr) && b < 0 { 0xFFFF } else { b };
    let r = zxc_ir::eval_bin(iop, ir, a as u64, b as u64);
    wrap_int(t, r as i64)
}

/// A constant: an integer, or an address (symbol, offset).
#[derive(Clone, Debug, PartialEq)]
pub enum CVal {
    Int(i64),
    /// A global/function by TU name, or a string literal.
    Addr(AddrBase, i64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum AddrBase {
    Global(String),
    Func(String),
    Str(u32),
}

/// Evaluate a constant expression (integer or address constant).
pub fn const_eval(e: &Expr, p: &[StructDef]) -> Option<CVal> {
    use CVal::*;
    let int = |e: &Expr| match const_eval(e, p) {
        Some(Int(v)) => Some(v),
        _ => None,
    };
    Some(match &e.k {
        EK::Num(v) => Int(*v),
        EK::Cast(x) => {
            let v = const_eval(x, p)?;
            match v {
                Int(i) if e.ty.is_integer() => Int(wrap_int(&e.ty, i)),
                Int(i) if e.ty.is_ptr() => Int(i & 0xFFFF),
                Int(_) => return None,
                Addr(..) if e.ty.is_ptr() || (e.ty.is_integer() && size_of(&e.ty, p) >= 2) => v,
                Addr(..) => return None,
            }
        }
        EK::Neg(x) => Int(wrap_int(&e.ty, int(x)?.wrapping_neg())),
        EK::BitNot(x) => Int(wrap_int(&e.ty, !int(x)?)),
        EK::Not(x) => match const_eval(x, p)? {
            Int(v) => Int((v == 0) as i64),
            Addr(..) => Int(0),
        },
        EK::Bin(op, a, b) => Int(fold_bin(*op, &e.ty, int(a)?, int(b)?)),
        EK::Cmp(op, a, b) => {
            let t = &a.ty;
            let (x, y) = (int(a)?, int(b)?);
            let (x, y) = if t.is_unsigned() { (x as u64 as i128 & 0xFFFF_FFFF, y as u64 as i128 & 0xFFFF_FFFF) } else { (x as i128, y as i128) };
            Int(match op {
                COp::Eq => x == y,
                COp::Ne => x != y,
                COp::Lt => x < y,
                COp::Le => x <= y,
                COp::Gt => x > y,
                COp::Ge => x >= y,
            } as i64)
        }
        EK::LogAnd(a, b) => Int((int(a)? != 0 && int(b)? != 0) as i64),
        EK::LogOr(a, b) => Int((int(a)? != 0 || int(b)? != 0) as i64),
        EK::Cond(c, a, b) => {
            if int(c)? != 0 {
                const_eval(a, p)?
            } else {
                const_eval(b, p)?
            }
        }
        EK::Comma(..) => return None,
        EK::PtrAdd(a, i, size) => match const_eval(a, p)? {
            Addr(base, off) => Addr(base, off + int(i)? * *size as i64),
            Int(v) => Int((v + int(i)? * *size as i64) & 0xFFFF),
        },
        EK::Decay(x) | EK::Addr(x) => lv_const(x, p)?,
        _ => return None,
    })
}

/// The address of a constant lvalue.
fn lv_const(e: &Expr, p: &[StructDef]) -> Option<CVal> {
    Some(match &e.k {
        EK::Global(n) => CVal::Addr(AddrBase::Global(n.to_string()), 0),
        EK::Func(n) => CVal::Addr(AddrBase::Func(n.to_string()), 0),
        EK::Str(i) => CVal::Addr(AddrBase::Str(*i), 0),
        EK::Member(s, off) => match lv_const(s, p)? {
            CVal::Addr(b, o) => CVal::Addr(b, o + *off as i64),
            CVal::Int(v) => CVal::Int((v + *off as i64) & 0xFFFF),
        },
        EK::Deref(x) => const_eval(x, p)?,
        _ => return None,
    })
}
