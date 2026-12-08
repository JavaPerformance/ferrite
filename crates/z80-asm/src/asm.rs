//! Passes over the parsed source.
//!
//! Every pass assembles the whole program. Symbols that are not defined
//! yet in the current pass are looked up in the previous pass's table
//! (forward references); passes repeat until the symbol table stops
//! changing, and the errors of that final pass are the result.

use std::cell::Cell;
use std::collections::HashMap;

use crate::encode::encode;
use crate::expr::{Expr, Scope, eval};
use crate::lex::Diag;
use crate::parse::{DataKind, Item, Kind, Line, parse_line};
use crate::{AsmError, Assembly, ListingLine};

const MAX_PASSES: usize = 12;
/// Most lines one pass may assemble, counting every repetition of a
/// `REPT` body: a runaway count stops with an error instead of hanging.
const MAX_LINES: usize = 4_000_000;

struct Sym {
    value: i64,
    line: usize,
    redefinable: bool,
}

struct Cond {
    /// Lines in the current branch are assembled.
    active: bool,
    /// The enclosing block is active.
    parent: bool,
    /// A branch has been taken already.
    taken: bool,
    in_else: bool,
    line: usize,
    col: usize,
}

/// A `REPT` block being repeated.
struct Rep {
    /// Index of the first body line and of the `ENDR` line.
    start: usize,
    endr: usize,
    count: i64,
    iter: i64,
    var: Option<(String, usize)>,
    /// Conditional nesting depth at the `REPT`.
    conds: usize,
}

struct Pass<'a> {
    prev: &'a HashMap<String, i64>,
    /// `REPT` line index -> its `ENDR` line index.
    pairs: &'a HashMap<usize, usize>,
    reps: Vec<Rep>,
    /// The next line to assemble, when not the following one.
    jump: Option<usize>,
    /// Lines assembled in this pass; past MAX_LINES REPT stops repeating.
    lines_done: usize,
    runaway: bool,
    syms: HashMap<String, Sym>,
    /// Current global label (scope for `.local` names).
    scope: String,
    pc: u32,
    /// Address of the current statement (`$`).
    here: u32,
    /// Column of the current statement.
    col: usize,
    mem: Vec<u8>,
    written: Vec<bool>,
    errors: Vec<(usize, Diag)>,
    entry: Option<u16>,
    listing: Vec<ListingLine>,
    conds: Vec<Cond>,
    line: usize,
    line_bytes: Vec<u8>,
    line_addr: Option<u16>,
    overflow: bool,
    ended: bool,
    /// A symbol lookup failed in this pass.
    missed: Cell<bool>,
    /// `BANK n`: the bank being assembled into (output at $C000-$FFFF).
    bank: Option<u8>,
    /// Main memory's location counter while a bank is assembled.
    main_pc: u32,
    /// Each bank's location counter (where its next `BANK n` goes on).
    bank_pc: [u32; 8],
    /// Each bank's image from $C000 and the bytes written (allocated on
    /// first use).
    bank_mem: Vec<(Vec<u8>, Vec<bool>)>,
    /// The bank of the current line's first byte.
    line_bank: Option<u8>,
}

impl Scope for Pass<'_> {
    fn symbol(&self, name: &str, col: usize) -> Result<i64, Diag> {
        let full = self.full_name(name);
        if let Some(s) = self.syms.get(&full) {
            return Ok(s.value);
        }
        if let Some(v) = self.prev.get(&full) {
            return Ok(*v);
        }
        self.missed.set(true);
        let msg = if name.starts_with('.') && !self.scope.is_empty() {
            format!("undefined local label '{name}' (looked for '{full}')")
        } else {
            format!("undefined symbol '{name}'")
        };
        Err(Diag { col, msg, undefined: Some(full) })
    }

    fn here(&self) -> i64 {
        self.here as i64
    }
}

impl<'a> Pass<'a> {
    fn new(prev: &'a HashMap<String, i64>, pairs: &'a HashMap<usize, usize>) -> Pass<'a> {
        Pass {
            prev,
            pairs,
            reps: Vec::new(),
            jump: None,
            lines_done: 0,
            runaway: false,
            syms: HashMap::new(),
            scope: String::new(),
            pc: 0,
            here: 0,
            col: 0,
            mem: vec![0; 0x10000],
            written: vec![false; 0x10000],
            errors: Vec::new(),
            entry: None,
            listing: Vec::new(),
            conds: Vec::new(),
            line: 0,
            line_bytes: Vec::new(),
            line_addr: None,
            overflow: false,
            ended: false,
            missed: Cell::new(false),
            bank: None,
            main_pc: 0,
            bank_pc: [0xC000; 8],
            bank_mem: Vec::new(),
            line_bank: None,
        }
    }

    fn full_name(&self, name: &str) -> String {
        if name.starts_with('.') { format!("{}{}", self.scope, name) } else { name.to_string() }
    }

    fn active(&self) -> bool {
        self.conds.last().is_none_or(|c| c.active)
    }

    fn error(&mut self, d: Diag) {
        self.errors.push((self.line, d));
    }

    fn eval(&self, e: &Expr) -> Result<i64, Diag> {
        eval(e, self)
    }

    fn emit(&mut self, b: u8) {
        if self.pc > 0xFFFF {
            if !self.overflow {
                self.overflow = true;
                let msg = match self.bank {
                    Some(n) => format!("bank {n} is full: output goes past address $FFFF (a bank holds 16384 bytes from $C000)"),
                    None => "output goes past address $FFFF".to_string(),
                };
                self.errors.push((self.line, Diag::new(self.col, msg)));
            }
            return;
        }
        let a = self.pc as usize;
        if let Some(n) = self.bank {
            if a < 0xC000 {
                if !self.overflow {
                    self.overflow = true;
                    let msg = format!("output in bank {n} must be at $C000-$FFFF (where the bank is paged in), not ${a:04X}");
                    self.errors.push((self.line, Diag::new(self.col, msg)));
                }
                return;
            }
            if self.bank_mem.is_empty() {
                self.bank_mem = (0..8).map(|_| (vec![0; 0x4000], vec![false; 0x4000])).collect();
            }
            let (mem, written) = &mut self.bank_mem[n as usize];
            mem[a - 0xC000] = b;
            written[a - 0xC000] = true;
            if self.line_addr.is_none() {
                self.line_bank = Some(n);
            }
        } else {
            self.mem[a] = b;
            self.written[a] = true;
        }
        self.line_addr.get_or_insert(a as u16);
        self.line_bytes.push(b);
        self.pc += 1;
    }

    fn define(&mut self, name: &str, col: usize, value: i64, redefinable: bool) {
        let full = self.full_name(name);
        if let Some(old) = self.syms.get(&full)
            && !(old.redefinable && redefinable)
        {
            let msg = format!("'{full}' is already defined (line {})", old.line);
            self.error(Diag::new(col, msg));
            return;
        }
        self.syms.insert(full, Sym { value, line: self.line, redefinable });
    }

    fn process_line(
        &mut self,
        parsed: &Result<Line, Diag>,
        text: &str,
        include: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) {
        self.line_bytes.clear();
        self.line_addr = None;
        self.line_bank = None;
        self.overflow = false;
        self.lines_done += 1;
        if self.lines_done > MAX_LINES && !self.runaway {
            self.runaway = true;
            self.reps.clear();
            let msg = format!("REPT expands to more than {MAX_LINES} lines");
            self.errors.push((self.line, Diag::new(0, msg)));
        }
        if !self.ended {
            match parsed {
                Err(d) => {
                    if self.active() {
                        self.error(d.clone());
                    }
                }
                Ok(l) => self.statements(l, include),
            }
        }
        let address = self.line_addr.unwrap_or(self.pc.min(0xFFFF) as u16);
        let bank = if self.line_addr.is_some() { self.line_bank } else { self.bank };
        self.listing.push(ListingLine {
            line: self.line,
            address,
            bytes: std::mem::take(&mut self.line_bytes),
            source: text.to_string(),
            bank,
        });
    }

    fn statements(&mut self, l: &Line, include: &mut dyn FnMut(&str) -> Option<Vec<u8>>) {
        let active = self.active();
        if active {
            for d in &l.errors {
                self.error(d.clone());
            }
        }
        if let Some((name, col)) = &l.label
            && active
        {
            match l.stmts.first().map(|s| &s.kind) {
                Some(Kind::Equ { expr, redefinable }) => {
                    self.here = self.pc;
                    match self.eval(expr) {
                        Ok(v) => self.define(name, *col, v, *redefinable),
                        Err(d) => self.error(d),
                    }
                }
                _ if l.is_equ => {} // the EQU did not parse
                _ => {
                    self.define(name, *col, self.pc as i64, false);
                    if !name.starts_with('.') {
                        self.scope = name.clone();
                    }
                }
            }
        }
        for s in &l.stmts {
            if self.ended {
                break;
            }
            self.here = self.pc;
            self.col = s.col;
            let col = s.col;
            match &s.kind {
                Kind::If(e) => {
                    let parent = self.active();
                    let v = if parent {
                        match self.eval(e) {
                            Ok(v) => v != 0,
                            Err(d) => {
                                self.error(d);
                                false
                            }
                        }
                    } else {
                        false
                    };
                    self.conds.push(Cond {
                        active: parent && v,
                        parent,
                        taken: v,
                        in_else: false,
                        line: self.line,
                        col,
                    });
                }
                Kind::IfDef { name, defined } => {
                    let parent = self.active();
                    let full = self.full_name(name);
                    // Only symbols defined above count, so every pass agrees.
                    let v = self.syms.contains_key(&full) == *defined;
                    self.conds.push(Cond {
                        active: parent && v,
                        parent,
                        taken: v,
                        in_else: false,
                        line: self.line,
                        col,
                    });
                }
                Kind::Else => match self.conds.last_mut() {
                    Some(c) if !c.in_else => {
                        c.active = c.parent && !c.taken;
                        c.taken = true;
                        c.in_else = true;
                    }
                    Some(_) => self.error(Diag::new(col, "second ELSE for the same IF")),
                    None => self.error(Diag::new(col, "ELSE without IF")),
                },
                Kind::Endif => {
                    if self.conds.pop().is_none() {
                        self.error(Diag::new(col, "ENDIF without IF"));
                    }
                }
                _ if !self.active() => {}
                Kind::Rept { count, var } => self.rept(count, var, col, l),
                Kind::Endr => self.endr(col),
                kind => self.exec(kind, col, l.label.is_some(), include),
            }
        }
    }

    /// `REPT count[,var]`: start repeating the body (or skip it).
    fn rept(&mut self, count: &Expr, var: &Option<(String, usize)>, col: usize, l: &Line) {
        let here = self.line - 1;
        let Some(&endr) = self.pairs.get(&here) else { return }; // unmatched: reported once
        if l.stmts.len() > 1 || l.label.is_some() {
            self.jump = Some(endr + 1);
            return self.error(Diag::new(col, "REPT must be alone on its line"));
        }
        let n = match self.eval(count) {
            Ok(n @ 0..=65536) => n,
            Ok(n) => {
                self.error(Diag::new(col, format!("REPT count {n} out of range (0..65536)")));
                0
            }
            Err(d) => {
                self.error(d);
                0
            }
        };
        if n == 0 || self.runaway {
            if n == 0 {
                self.jump = Some(endr + 1);
            }
            return;
        }
        if let Some((name, c)) = var {
            self.define(name, *c, 0, true);
        }
        self.reps.push(Rep { start: here + 1, endr, count: n, iter: 0, var: var.clone(), conds: self.conds.len() });
    }

    /// `ENDR`: the next repetition, or on past the block.
    fn endr(&mut self, col: usize) {
        let here = self.line - 1;
        match self.reps.last_mut() {
            Some(r) if r.endr == here => {
                if self.conds.len() != r.conds {
                    self.error(Diag::new(col, "an IF inside REPT has no ENDIF before ENDR"));
                    self.reps.pop();
                    return;
                }
                r.iter += 1;
                if r.iter < r.count {
                    let (start, iter, var) = (r.start, r.iter, r.var.clone());
                    if let Some((name, c)) = var {
                        self.define(&name, c, iter, true);
                    }
                    self.jump = Some(start);
                } else {
                    self.reps.pop();
                }
            }
            _ if self.runaway || !self.pairs.values().any(|&e| e == here) => {}
            _ => self.error(Diag::new(col, "ENDR of a REPT that was not assembled (IF/ENDIF crosses the block)")),
        }
    }

    fn exec(&mut self, kind: &Kind, col: usize, has_label: bool, include: &mut dyn FnMut(&str) -> Option<Vec<u8>>) {
        match kind {
            Kind::Equ { .. } => {
                if !has_label {
                    self.error(Diag::new(col, "EQU needs a label"));
                }
            }
            Kind::Org(e) => match self.eval(e) {
                Ok(v @ 0..=0xFFFF) => self.pc = v as u32,
                Ok(v) => self.error(Diag::new(col, format!("ORG address {v} out of range (0..65535)"))),
                Err(d) => self.error(d),
            },
            Kind::Data { kind, items } => {
                for item in items {
                    match item {
                        Item::Bytes(b) => {
                            if *kind == DataKind::Word {
                                for &c in b {
                                    self.emit(c);
                                    self.emit(0);
                                }
                            } else {
                                let n = b.len();
                                for (i, &c) in b.iter().enumerate() {
                                    let last = i + 1 == n && *kind == DataKind::Bit7;
                                    self.emit(if last { c | 0x80 } else { c });
                                }
                            }
                        }
                        Item::Expr(e, c) => {
                            let v = match self.eval(e) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.error(d);
                                    0
                                }
                            };
                            if *kind == DataKind::Word {
                                if !(-32768..=65535).contains(&v) {
                                    self.error(Diag::new(*c, format!("word value {v} out of range (-32768..65535)")));
                                }
                                self.emit(v as u8);
                                self.emit((v >> 8) as u8);
                            } else {
                                if !(-128..=255).contains(&v) {
                                    self.error(Diag::new(*c, format!("byte value {v} out of range (-128..255)")));
                                }
                                self.emit(v as u8);
                            }
                        }
                    }
                }
                if *kind == DataKind::Zero {
                    self.emit(0);
                }
            }
            Kind::Space { count, fill } => {
                let n = match self.eval(count) {
                    Ok(n @ 0..=0x10000) => n,
                    Ok(n) => return self.error(Diag::new(col, format!("DS size {n} out of range (0..65536)"))),
                    Err(d) => return self.error(d),
                };
                let f = self.fill(fill.as_ref());
                for _ in 0..n {
                    self.emit(f);
                }
            }
            Kind::Align { n, fill } => {
                let n = match self.eval(n) {
                    Ok(n @ 1..=0x10000) => n as u32,
                    Ok(n) => return self.error(Diag::new(col, format!("ALIGN {n} out of range (1..65536)"))),
                    Err(d) => return self.error(d),
                };
                let f = self.fill(fill.as_ref());
                let pad = (n - self.pc % n) % n;
                for _ in 0..pad {
                    self.emit(f);
                }
            }
            Kind::Incbin { file, offset, len } => {
                let Some(data) = include(file) else {
                    return self.error(Diag::new(col, format!("cannot read file '{file}'")));
                };
                let off = match offset.as_ref().map(|e| self.eval(e)).transpose() {
                    Ok(o) => o.unwrap_or(0),
                    Err(d) => return self.error(d),
                };
                let len = match len.as_ref().map(|e| self.eval(e)).transpose() {
                    Ok(l) => l,
                    Err(d) => return self.error(d),
                };
                let size = data.len() as i64;
                let end = len.map_or(size, |l| off.saturating_add(l));
                if off < 0 || end < off || end > size {
                    let msg = format!("INCBIN range {off}..{end} is outside '{file}' ({size} bytes)");
                    return self.error(Diag::new(col, msg));
                }
                for &b in &data[off as usize..end as usize] {
                    self.emit(b);
                }
            }
            Kind::Bank(e) => {
                if let Some(n) = self.bank {
                    self.bank_pc[n as usize] = self.pc;
                }
                match e {
                    None if self.bank.is_none() => self.error(Diag::new(col, "ENDBANK without BANK")),
                    None => {
                        self.bank = None;
                        self.pc = self.main_pc;
                    }
                    Some(e) => match self.eval(e) {
                        Ok(n @ (2 | 5)) => self.error(Diag::new(
                            col,
                            format!("bank {n} is always paged in at {} on the 128K: it is main memory", if n == 2 { "$8000" } else { "$4000" }),
                        )),
                        Ok(n @ 0..=7) => {
                            if self.bank.is_none() {
                                self.main_pc = self.pc;
                            }
                            self.bank = Some(n as u8);
                            self.pc = self.bank_pc[n as usize];
                        }
                        Ok(n) => self.error(Diag::new(col, format!("there is no bank {n} (0-7)"))),
                        Err(d) => self.error(d),
                    },
                }
            }
            Kind::End(e) => {
                if let Some(e) = e {
                    self.set_entry(e, col);
                }
                self.ended = true;
            }
            Kind::Ent(e) => match e {
                Some(e) => self.set_entry(e, col),
                None => self.entry = Some(self.pc as u16),
            },
            Kind::Assert(e) => match self.eval(e) {
                Ok(0) => self.error(Diag::new(col, "assertion failed")),
                Ok(_) => {}
                Err(d) => self.error(d),
            },
            Kind::Instr { mnem, spelled, ops } => match encode(mnem, spelled, ops, col, self, self.here as i64) {
                Ok((bytes, verr)) => {
                    for b in bytes {
                        self.emit(b);
                    }
                    if let Some(d) = verr {
                        self.error(d);
                    }
                }
                Err(d) => self.error(d),
            },
            Kind::If(_) | Kind::IfDef { .. } | Kind::Else | Kind::Endif | Kind::Rept { .. } | Kind::Endr => {
                unreachable!()
            }
        }
    }

    fn fill(&mut self, fill: Option<&Expr>) -> u8 {
        match fill.map(|e| self.eval(e)) {
            None => 0,
            Some(Ok(v @ -128..=255)) => v as u8,
            Some(Ok(v)) => {
                self.error(Diag::new(self.col, format!("fill byte {v} out of range (-128..255)")));
                0
            }
            Some(Err(d)) => {
                self.error(d);
                0
            }
        }
    }

    fn set_entry(&mut self, e: &Expr, col: usize) {
        match self.eval(e) {
            Ok(v @ 0..=0xFFFF) => self.entry = Some(v as u16),
            Ok(v) => self.error(Diag::new(col, format!("entry address {v} out of range (0..65535)"))),
            Err(d) => self.error(d),
        }
    }

    fn finish_conds(&mut self) {
        if !self.ended {
            for c in std::mem::take(&mut self.conds) {
                self.errors.push((c.line, Diag::new(c.col, "IF without ENDIF")));
            }
        }
    }

    fn values(&self) -> HashMap<String, i64> {
        self.syms.iter().map(|(k, s)| (k.clone(), s.value)).collect()
    }
}

/// Assemble `source`; `include` loads INCBIN files.
pub(crate) fn assemble(source: &str, include: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Assembly, Vec<AsmError>> {
    let mut texts: Vec<&str> = source.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    if texts.len() > 1 && texts.last() == Some(&"") {
        texts.pop();
    }
    let parsed: Vec<Result<Line, Diag>> = texts.iter().map(|t| parse_line(t)).collect();
    let (pairs, rept_errors) = match_repts(&parsed);
    // INCBIN files are read once.
    let mut files: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    let mut load = |name: &str| files.entry(name.to_string()).or_insert_with(|| include(name)).clone();

    let mut prev: HashMap<String, i64> = HashMap::new();
    let mut pass_no = 0;
    loop {
        let mut p = Pass::new(&prev, &pairs);
        p.errors.extend(rept_errors.iter().cloned());
        let mut i = 0;
        while i < parsed.len() {
            p.line = i + 1;
            p.process_line(&parsed[i], texts[i], &mut load);
            i = p.jump.take().unwrap_or(i + 1);
        }
        p.finish_conds();
        let values = p.values();
        let missed = p.missed.get();
        let done = p.detach();
        // A first pass without any unresolved name used only backward
        // references; later passes are final once nothing changes.
        let converged = (pass_no == 0 && !missed) || (pass_no > 0 && values == prev);
        pass_no += 1;
        if converged || pass_no == MAX_PASSES {
            return finish(done, converged);
        }
        prev = values;
    }
}

/// Pair every `REPT` line with its `ENDR` (by nesting, whatever the
/// conditionals around them say), and the errors for unmatched ones.
fn match_repts(parsed: &[Result<Line, Diag>]) -> (HashMap<usize, usize>, Vec<(usize, Diag)>) {
    let mut pairs = HashMap::new();
    let mut errors = Vec::new();
    let mut open: Vec<(usize, usize)> = Vec::new();
    for (i, l) in parsed.iter().enumerate() {
        let Ok(l) = l else { continue };
        for s in &l.stmts {
            match s.kind {
                Kind::Rept { .. } => open.push((i, s.col)),
                Kind::Endr => match open.pop() {
                    Some((r, _)) => {
                        pairs.insert(r, i);
                    }
                    None => errors.push((i + 1, Diag::new(s.col, "ENDR without REPT"))),
                },
                _ => {}
            }
        }
    }
    for (r, col) in open {
        errors.push((r + 1, Diag::new(col, "REPT without ENDR")));
    }
    (pairs, errors)
}

/// The parts of a finished pass that outlive the previous symbol table.
struct Done {
    syms: HashMap<String, Sym>,
    mem: Vec<u8>,
    written: Vec<bool>,
    errors: Vec<(usize, Diag)>,
    entry: Option<u16>,
    listing: Vec<ListingLine>,
    bank_mem: Vec<(Vec<u8>, Vec<bool>)>,
}

impl Pass<'_> {
    fn detach(self) -> Done {
        Done {
            syms: self.syms,
            mem: self.mem,
            written: self.written,
            errors: self.errors,
            entry: self.entry,
            listing: self.listing,
            bank_mem: self.bank_mem,
        }
    }
}

fn finish(p: Done, converged: bool) -> Result<Assembly, Vec<AsmError>> {
    let mut errors: Vec<AsmError> = p
        .errors
        .into_iter()
        .map(|(line, d)| {
            let mut message = d.msg;
            if let Some(name) = &d.undefined {
                let similar = p.syms.keys().filter(|k| k.eq_ignore_ascii_case(name) && *k != name).min();
                if let Some(s) = similar {
                    message += &format!(" (symbols are case-sensitive: did you mean '{s}'?)");
                }
            }
            AsmError { line, column: d.col + 1, message }
        })
        .collect();
    if !converged {
        errors.push(AsmError {
            line: 1,
            column: 1,
            message: format!(
                "symbol values still change after {MAX_PASSES} passes (an address depends on a symbol defined after it)"
            ),
        });
    }
    if !errors.is_empty() {
        errors.sort_by_key(|e| (e.line, e.column));
        errors.dedup_by(|a, b| a.line == b.line && a.column == b.column && a.message == b.message);
        return Err(errors);
    }
    let mut chunks = Vec::new();
    let mut a = 0usize;
    while a < 0x10000 {
        if p.written[a] {
            let start = a;
            while a < 0x10000 && p.written[a] {
                a += 1;
            }
            chunks.push((start as u16, p.mem[start..a].to_vec()));
        } else {
            a += 1;
        }
    }
    let mut banks = Vec::new();
    for (n, (mem, written)) in p.bank_mem.iter().enumerate() {
        let mut a = 0usize;
        while a < 0x4000 {
            if written[a] {
                let start = a;
                while a < 0x4000 && written[a] {
                    a += 1;
                }
                banks.push((n as u8, (0xC000 + start) as u16, mem[start..a].to_vec()));
            } else {
                a += 1;
            }
        }
    }
    let mut symbols: Vec<(String, u16)> = p.syms.into_iter().map(|(k, s)| (k, s.value as u16)).collect();
    symbols.sort();
    Ok(Assembly { chunks, entry: p.entry, symbols, listing: p.listing, banks })
}
