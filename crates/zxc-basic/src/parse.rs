//! The parser: tokens to [`Program`].
//!
//! Operator precedence, lowest first (settled by oracle experiments
//! against zxbc, recorded in `tests/oracle.rs`): `OR`; `AND`; `XOR`;
//! `NOT` (prefix, its operand a comparison); comparisons (left
//! associative); `bOR`; `bAND` and `bXOR`; `SHL` `SHR`; `bNOT` (prefix,
//! its operand an addition); `+ -`; `MOD`; `* /`; unary `-`; `^` (right
//! associative).

use zxc_ir::Loc;

use crate::ast::*;
use crate::lex::{Kw, Tok, Token};
use crate::{Diagnostic, Severity};

pub struct Parser<'a> {
    toks: Vec<Token>,
    i: usize,
    /// An operand parsed before the expression levels (`name (x) + 1`).
    pending: Option<Expr>,
    files: &'a [String],
    pub diags: Vec<Diagnostic>,
}

type PResult<T> = Result<T, ()>;

fn type_kw(k: Kw) -> Option<TypeName> {
    Some(match k {
        Kw::Byte => TypeName::Byte,
        Kw::UByte => TypeName::UByte,
        Kw::Integer => TypeName::Integer,
        Kw::UInteger => TypeName::UInteger,
        Kw::Long => TypeName::Long,
        Kw::ULong => TypeName::ULong,
        Kw::Fixed => TypeName::Fixed,
        Kw::Float => TypeName::Float,
        Kw::String => TypeName::String,
        _ => return None,
    })
}

impl<'a> Parser<'a> {
    pub fn new(toks: Vec<Token>, files: &'a [String]) -> Parser<'a> {
        Parser { toks, i: 0, pending: None, files, diags: Vec::new() }
    }

    // ------------------------------------------------------------ tokens

    fn tok(&self) -> &Tok {
        &self.toks[self.i.min(self.toks.len() - 1)].tok
    }

    fn peek_at(&self, k: usize) -> &Tok {
        &self.toks[(self.i + k).min(self.toks.len() - 1)].tok
    }

    fn token(&self) -> &Token {
        &self.toks[self.i.min(self.toks.len() - 1)]
    }

    /// A PRINT-item keyword is here, about to name an array, a SUB or a
    /// FUNCTION: `name(...)` would read as the keyword at the start of a
    /// statement (`INK (2)`) or of a PRINT item (`TAB (3)`), so it is an
    /// error (M10b; a variable or CONST may have the name).
    fn soft_callable(&mut self, what: &str) -> PResult<()> {
        if let Tok::Kw(k) = self.tok().clone()
            && crate::lex::soft(k)
        {
            let w = self.token().word.clone().unwrap_or_default();
            let kn = crate::lex::keyword_name(k);
            let wins = if matches!(k, Kw::At | Kw::Tab) { "of a PRINT item is PRINT's" } else { "of a statement is the colour statement" };
            self.error(format!("{w} cannot name {what}: {kn} (...) at the start {wins} {kn}; choose another name (a variable or CONST may be called {w})"))?;
        }
        Ok(())
    }

    /// A PRINT-item keyword (`lex::soft`) here is a name: the token
    /// becomes the identifier as written (M10b). False if it is not one.
    fn soft_name(&mut self) -> bool {
        let i = self.i.min(self.toks.len() - 1);
        let t = &mut self.toks[i];
        match (&t.tok, &t.word) {
            (Tok::Kw(k), Some(w)) if crate::lex::soft(*k) => {
                t.tok = Tok::Ident(w.clone(), false);
                true
            }
            _ => false,
        }
    }

    fn loc(&self) -> Loc {
        let t = self.token();
        Loc::new(t.file, t.line, t.col)
    }

    fn bump(&mut self) -> Tok {
        let t = self.tok().clone();
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        t
    }

    fn is_kw(&self, k: Kw) -> bool {
        *self.tok() == Tok::Kw(k)
    }

    fn is_sym(&self, s: &str) -> bool {
        matches!(self.tok(), Tok::Sym(x) if *x == s)
    }

    fn eat_kw(&mut self, k: Kw) -> bool {
        if self.is_kw(k) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_sym(&mut self, s: &str) -> bool {
        if self.is_sym(s) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn error_at(&mut self, loc: Loc, msg: String) {
        let file = self.files.get(loc.file as usize).cloned().unwrap_or_default();
        self.diags.push(Diagnostic::new(&file, loc.line, loc.col, Severity::Error, msg));
    }

    fn error(&mut self, msg: String) -> PResult<()> {
        let l = self.loc();
        self.error_at(l, msg);
        Err(())
    }

    fn describe(t: &Tok) -> String {
        match t {
            Tok::Ident(n, d) => format!("'{n}{}'", if *d { "$" } else { "" }),
            Tok::Kw(k) => crate::lex::keyword_name(*k).to_string(),
            Tok::Int(v) => v.to_string(),
            Tok::Float(_, t) => t.clone(),
            Tok::Str(_) => "a string".into(),
            Tok::Sym(s) => format!("'{s}'"),
            Tok::Pragma(_) => "#pragma".into(),
            Tok::Asm(_) => "ASM".into(),
            Tok::Newline => "the end of the line".into(),
            Tok::Eof => "the end of the file".into(),
        }
    }

    fn expect_sym(&mut self, s: &str) -> PResult<()> {
        if self.eat_sym(s) {
            return Ok(());
        }
        let d = Self::describe(self.tok());
        self.error(format!("expected '{s}', found {d}"))
    }

    fn expect_kw(&mut self, k: Kw) -> PResult<()> {
        if self.eat_kw(k) {
            return Ok(());
        }
        let d = Self::describe(self.tok());
        self.error(format!("expected {}, found {d}", crate::lex::keyword_name(k)))
    }

    fn ident(&mut self) -> PResult<(String, bool)> {
        self.soft_name();
        match self.tok().clone() {
            Tok::Ident(n, d) => {
                self.bump();
                Ok((n, d))
            }
            t => {
                let d = Self::describe(&t);
                self.error(format!("expected a name, found {d}"))?;
                unreachable!()
            }
        }
    }

    /// At the end of a statement (`:`, end of line)?
    fn at_end(&self) -> bool {
        matches!(self.tok(), Tok::Newline | Tok::Eof) || self.is_sym(":") || self.is_kw(Kw::Else)
    }

    /// Skip to the end of the statement (after an error).
    fn recover(&mut self) {
        while !matches!(self.tok(), Tok::Newline | Tok::Eof) && !self.is_sym(":") {
            self.bump();
        }
    }

    fn type_name(&mut self) -> PResult<TypeName> {
        if let Tok::Kw(k) = self.tok()
            && let Some(t) = type_kw(*k)
        {
            self.bump();
            return Ok(t);
        }
        // A TYPE's name, `name PTR` its address.
        if let Tok::Ident(n, false) = self.tok().clone() {
            self.bump();
            let id = crate::ast::type_id(&n);
            if matches!(self.tok(), Tok::Ident(p, false) if p.eq_ignore_ascii_case("PTR")) {
                self.bump();
                return Ok(TypeName::RecPtr(id));
            }
            return Ok(TypeName::Record(id));
        }
        let d = Self::describe(self.tok());
        self.error(format!("expected a type (Byte, UByte, Integer, UInteger, Long, ULong, Fixed, Float, String or a TYPE's name), found {d}"))?;
        unreachable!()
    }

    /// A field's name after `.` (keywords are fine: `p.next`, `a.step`).
    fn field_name(&mut self) -> PResult<String> {
        match self.tok().clone() {
            Tok::Kw(k) => {
                self.bump();
                Ok(crate::lex::keyword_name(k).to_ascii_lowercase())
            }
            _ => Ok(self.ident()?.0),
        }
    }

    /// `.field` and `.field(args)` after a variable, element or call.
    fn field_path(&mut self, mut e: Expr) -> PResult<Expr> {
        while self.is_sym(".") {
            let l = self.loc();
            self.bump();
            let f = self.field_name()?;
            let a = if self.is_sym("(") { self.args()? } else { Vec::new() };
            e = Expr::Field(Box::new(e), f, a, l);
        }
        Ok(e)
    }

    // ------------------------------------------------------------ program

    pub fn program(&mut self) -> Program {
        let mut p = Program::default();
        loop {
            match self.tok() {
                Tok::Eof => break,
                Tok::Newline => {
                    self.bump();
                    continue;
                }
                Tok::Sym(":") => {
                    self.bump();
                    continue;
                }
                _ => {}
            }
            if self.is_kw(Kw::Sub) || self.is_kw(Kw::Function) {
                if let Ok(f) = self.func_def() {
                    p.items.push(Item::Func(f));
                } else {
                    self.recover();
                }
                continue;
            }
            if self.is_kw(Kw::Declare) {
                match self.declare() {
                    Ok(item) => p.items.push(item),
                    Err(()) => self.recover(),
                }
                continue;
            }
            if self.is_kw(Kw::End) && matches!(self.peek_at(1), Tok::Kw(Kw::Sub | Kw::Function | Kw::If | Kw::While)) {
                let l = self.loc();
                let what = Self::describe(self.peek_at(1));
                self.error_at(l, format!("END {what} without a matching start"));
                self.bump();
                self.bump();
                continue;
            }
            if let Tok::Kw(k @ (Kw::Next | Kw::Wend | Kw::Loop | Kw::ElseIf | Kw::EndIf)) = self.tok() {
                let l = self.loc();
                let k = crate::lex::keyword_name(*k);
                self.error_at(l, format!("{k} without a matching start"));
                self.bump();
                self.recover();
                continue;
            }
            let mut out = Vec::new();
            self.statement(&mut out);
            for s in out {
                p.items.push(Item::Stmt(s));
            }
        }
        p
    }

    /// Statements until one of the terminators (not consumed). A
    /// terminator is checked at statement starts: `END IF`, `ELSE`, ...
    fn block(&mut self, stop: &dyn Fn(&Parser) -> bool) -> Vec<Stmt> {
        let mut out = Vec::new();
        loop {
            match self.tok() {
                Tok::Eof => return out,
                Tok::Newline => {
                    self.bump();
                    continue;
                }
                Tok::Sym(":") => {
                    self.bump();
                    continue;
                }
                _ => {}
            }
            if stop(self) {
                return out;
            }
            if self.is_kw(Kw::Sub) || self.is_kw(Kw::Function) {
                let _ = self.error("SUB and FUNCTION are defined at the top level, not inside a block".into());
                self.recover();
                continue;
            }
            self.statement(&mut out);
        }
    }

    fn end_is(&self, k: Kw) -> bool {
        self.is_kw(Kw::End) && *self.peek_at(1) == Tok::Kw(k)
    }

    /// One statement (with a leading label or line number, which add a
    /// `Label`).
    fn statement(&mut self, out: &mut Vec<Stmt>) {
        let t = self.token().clone();
        if t.first {
            if let Tok::Int(n) = t.tok {
                self.bump();
                out.push(Stmt::Label(n.to_string(), Loc::new(t.file, t.line, t.col)));
                if self.at_end() {
                    return;
                }
            } else if let Tok::Ident(n, false) = &t.tok
                && *self.peek_at(1) == Tok::Sym(":")
            {
                self.bump();
                self.bump();
                out.push(Stmt::Label(n.clone(), Loc::new(t.file, t.line, t.col)));
                return;
            }
        }
        match self.stmt() {
            Ok(s) => out.push(s),
            Err(()) => self.recover(),
        }
        if !self.at_end() && !matches!(self.tok(), Tok::Kw(Kw::Else)) {
            let d = Self::describe(self.tok());
            let _ = self.error(format!("unexpected {d} after the statement"));
            self.recover();
        }
    }

    fn stmt(&mut self) -> PResult<Stmt> {
        let loc = self.loc();
        let t = self.tok().clone();
        match t {
            Tok::Pragma(p) => {
                self.bump();
                let (n, v) = match p.split_once('=') {
                    Some((n, v)) => (n.trim().to_string(), v.trim().to_string()),
                    None => (p.trim().to_string(), String::new()),
                };
                Ok(Stmt::Pragma(n, v, loc))
            }
            // `ink = 2`, `at(1) = 0`, `tab`: a name (INK 2 stays the
            // colour statement).
            Tok::Kw(k)
                if crate::lex::soft(k)
                    && (matches!(self.peek_at(1), Tok::Sym("=")) || matches!(k, Kw::At | Kw::Tab))
                    && self.soft_name() =>
            {
                self.ident_stmt(loc)
            }
            Tok::Kw(k) => self.kw_stmt(k, loc),
            Tok::Ident(..) => self.ident_stmt(loc),
            Tok::Asm(_) => {
                self.error("END ASM without ASM".into())?;
                unreachable!()
            }
            other => {
                let d = Self::describe(&other);
                self.error(format!("expected a statement, found {d}"))?;
                unreachable!()
            }
        }
    }

    fn ident_stmt(&mut self, loc: Loc) -> PResult<Stmt> {
        let (name, _) = self.ident()?;
        // INPUT is a function (input.bas), as in zxbc, not a statement.
        if name.eq_ignore_ascii_case("input") && matches!(self.tok(), Tok::Ident(..) | Tok::Str(..)) {
            self.error_at(
                loc,
                "INPUT is not a statement in this BASIC: #include <input.bas> and read a line with a$ = input(n) (n: the most characters), then VAL(a$) for a number".into(),
            );
            return Err(());
        }
        let mut args = Vec::new();
        let had_paren = self.is_sym("(");
        if had_paren {
            args = self.args()?;
        }
        // A record field: `r.x = e`, `a(i).x(j) = e`.
        let mut path = Vec::new();
        while self.is_sym(".") {
            let l = self.loc();
            self.bump();
            let f = self.field_name()?;
            let a = if self.is_sym("(") { self.args()? } else { Vec::new() };
            path.push((f, a, l));
        }
        if !path.is_empty() {
            self.expect_sym("=")?;
            let e = self.expr()?;
            return Ok(Stmt::Let(LValue { name, args, loc, path }, e, loc));
        }
        // Assignment.
        if self.eat_sym("=") {
            let e = self.expr()?;
            return Ok(Stmt::Let(LValue::new(name, args, loc), e, loc));
        }
        // A SUB call: name, name(args) or name arg, arg.
        if !had_paren && !self.at_end() {
            let mut a = vec![Arg::E(self.expr()?)];
            while self.eat_sym(",") {
                a.push(Arg::E(self.expr()?));
            }
            args = a;
        } else if had_paren && !self.at_end() {
            // `name (x) + 1, y`: the parentheses were part of the first argument.
            let first = match args.as_slice() {
                [Arg::E(e)] => e.clone(),
                _ => {
                    let d = Self::describe(self.tok());
                    self.error(format!("unexpected {d}"))?;
                    unreachable!()
                }
            };
            let e = self.expr_rest(first)?;
            let mut a = vec![Arg::E(e)];
            while self.eat_sym(",") {
                a.push(Arg::E(self.expr()?));
            }
            args = a;
        }
        Ok(Stmt::Call(name, args, loc))
    }

    fn kw_stmt(&mut self, k: Kw, loc: Loc) -> PResult<Stmt> {
        match k {
            Kw::Let => {
                self.bump();
                let (name, _) = self.ident()?;
                let args = if self.is_sym("(") { self.args()? } else { Vec::new() };
                let mut path = Vec::new();
                while self.is_sym(".") {
                    let l = self.loc();
                    self.bump();
                    let f = self.field_name()?;
                    let a = if self.is_sym("(") { self.args()? } else { Vec::new() };
                    path.push((f, a, l));
                }
                self.expect_sym("=")?;
                let e = self.expr()?;
                Ok(Stmt::Let(LValue { name, args, loc, path }, e, loc))
            }
            Kw::Dim => {
                self.bump();
                self.dim(loc)
            }
            Kw::Redim => {
                self.bump();
                self.redim(loc)
            }
            Kw::Erase => {
                self.bump();
                self.erase(loc)
            }
            Kw::Load | Kw::Save | Kw::Verify => {
                self.bump();
                self.tape(k, loc)
            }
            Kw::Lprint => {
                self.bump();
                let Stmt::Print(items, _) = self.print(loc)? else { unreachable!() };
                Ok(Stmt::Printer(PrinterOp::Lprint, items, loc))
            }
            Kw::Llist | Kw::Copy => {
                self.bump();
                Ok(Stmt::Printer(if k == Kw::Llist { PrinterOp::Llist } else { PrinterOp::Copy }, Vec::new(), loc))
            }
            Kw::Const => {
                self.bump();
                let (name, dollar) = self.ident()?;
                let mut ty = if dollar { Some(TypeName::String) } else { None };
                if self.eat_kw(Kw::As) {
                    ty = Some(self.type_name()?);
                }
                self.expect_sym("=")?;
                let e = self.expr()?;
                Ok(Stmt::Const(name, ty, e, loc))
            }
            Kw::Print => {
                self.bump();
                self.print(loc)
            }
            Kw::If => {
                self.bump();
                self.if_stmt(loc)
            }
            Kw::For => {
                self.bump();
                self.for_stmt(loc)
            }
            Kw::While => {
                self.bump();
                let c = self.expr()?;
                let body = self.block(&|p: &Parser| p.is_kw(Kw::Wend) || p.end_is(Kw::While));
                if self.eat_kw(Kw::Wend) {
                } else if self.end_is(Kw::While) {
                    self.bump();
                    self.bump();
                } else {
                    self.error_at(loc, "WHILE without WEND".into());
                    return Err(());
                }
                Ok(Stmt::While(c, body, loc))
            }
            Kw::Do => {
                self.bump();
                let pre = self.do_cond()?;
                let body = self.block(&|p: &Parser| p.is_kw(Kw::Loop));
                let end_loc = self.loc();
                if !self.eat_kw(Kw::Loop) {
                    self.error_at(loc, "DO without LOOP".into());
                    return Err(());
                }
                let post = self.do_cond()?;
                if pre.is_some() && post.is_some() {
                    self.error_at(loc, "DO ... LOOP has a condition at both ends".into());
                }
                Ok(Stmt::Do { pre, post, body, end_loc, loc })
            }
            Kw::Exit | Kw::Continue => {
                self.bump();
                let kind = match self.bump() {
                    Tok::Kw(Kw::For) => LoopKind::For,
                    Tok::Kw(Kw::While) => LoopKind::While,
                    Tok::Kw(Kw::Do) => LoopKind::Do,
                    // Not in the dialect (zxbc rejects it): RETURN leaves
                    // a SUB or FUNCTION.
                    Tok::Kw(w @ (Kw::Sub | Kw::Function)) if k == Kw::Exit => {
                        let n = crate::lex::keyword_name(w);
                        self.error_at(loc, format!("EXIT {n} is not Boriel BASIC: use RETURN to leave a {n}"));
                        return Err(());
                    }
                    t => {
                        let d = Self::describe(&t);
                        self.error_at(loc, format!("expected FOR, WHILE or DO after {}, found {d}", crate::lex::keyword_name(k)));
                        return Err(());
                    }
                };
                // `CONTINUE FOR i` / `EXIT FOR i`: the variable is optional.
                if matches!(self.tok(), Tok::Ident(..)) {
                    self.bump();
                }
                Ok(if k == Kw::Exit { Stmt::Exit(kind, loc) } else { Stmt::Continue(kind, loc) })
            }
            Kw::Goto | Kw::Gosub | Kw::Go => {
                self.bump();
                let sub = if k == Kw::Go {
                    match self.bump() {
                        Tok::Kw(Kw::To) => false,
                        Tok::Kw(Kw::Sub) => true,
                        _ => {
                            self.error_at(loc, "expected GO TO or GO SUB".into());
                            return Err(());
                        }
                    }
                } else {
                    k == Kw::Gosub
                };
                let target = self.label_ref()?;
                Ok(if sub { Stmt::Gosub(target, loc) } else { Stmt::Goto(target, loc) })
            }
            Kw::Data => {
                self.bump();
                let mut items = vec![self.expr()?];
                while self.eat_sym(",") {
                    items.push(self.expr()?);
                }
                Ok(Stmt::Data(items, loc))
            }
            Kw::Read => {
                self.bump();
                let mut vs = Vec::new();
                loop {
                    let l = self.loc();
                    let (name, _) = self.ident()?;
                    let args = if self.is_sym("(") { self.args()? } else { Vec::new() };
                    let mut lv = LValue::new(name, args, l);
                    while self.is_sym(".") {
                        let fl = self.loc();
                        self.bump();
                        let f = self.field_name()?;
                        let a = if self.is_sym("(") { self.args()? } else { Vec::new() };
                        lv.path.push((f, a, fl));
                    }
                    vs.push(lv);
                    if !self.eat_sym(",") {
                        break;
                    }
                }
                Ok(Stmt::Read(vs, loc))
            }
            Kw::Restore => {
                self.bump();
                let l = if self.at_end() { None } else { Some(self.label_ref()?) };
                Ok(Stmt::Restore(l, loc))
            }
            Kw::On => {
                self.bump();
                let n = self.expr()?;
                let sub = match self.bump() {
                    Tok::Kw(Kw::Goto) => false,
                    Tok::Kw(Kw::Gosub) => true,
                    Tok::Kw(Kw::Go) => match self.bump() {
                        Tok::Kw(Kw::To) => false,
                        Tok::Kw(Kw::Sub) => true,
                        _ => {
                            self.error_at(loc, "expected GO TO or GO SUB after ON n".into());
                            return Err(());
                        }
                    },
                    t => {
                        let d = Self::describe(&t);
                        self.error_at(loc, format!("ON n needs GOTO or GOSUB and a list of labels (ON n GOTO a, b, c), found {d}"));
                        return Err(());
                    }
                };
                let mut targets = vec![self.label_ref()?];
                while self.eat_sym(",") {
                    targets.push(self.label_ref()?);
                }
                Ok(Stmt::On(n, sub, targets, loc))
            }
            Kw::Return => {
                self.bump();
                let e = if self.at_end() { None } else { Some(self.expr()?) };
                Ok(Stmt::Return(e, loc))
            }
            Kw::End => {
                self.bump();
                if let Tok::Kw(x @ (Kw::If | Kw::Sub | Kw::Function | Kw::While | Kw::Asm | Kw::Type | Kw::Module)) = self.tok() {
                    let w = crate::lex::keyword_name(*x);
                    self.error(format!("END {w} without a matching start"))?;
                }
                let e = if self.at_end() { None } else { Some(self.expr()?) };
                Ok(Stmt::End(e, loc))
            }
            Kw::Stop => {
                self.bump();
                Ok(Stmt::Stop(loc))
            }
            Kw::Cls => {
                self.bump();
                Ok(Stmt::Cls(loc))
            }
            Kw::Border => {
                self.bump();
                Ok(Stmt::Border(self.expr()?, loc))
            }
            Kw::Pause => {
                self.bump();
                Ok(Stmt::Pause(self.expr()?, loc))
            }
            Kw::Beep => {
                self.bump();
                let d = self.expr()?;
                self.expect_sym(",")?;
                Ok(Stmt::Beep(d, self.expr()?, loc))
            }
            Kw::Poke => {
                self.bump();
                let mut ty = None;
                if let Tok::Kw(k) = self.tok()
                    && let Some(t) = type_kw(*k)
                {
                    self.bump();
                    ty = Some(t);
                }
                let a = self.expr()?;
                self.expect_sym(",")?;
                Ok(Stmt::Poke(ty, a, self.expr()?, loc))
            }
            Kw::Out => {
                self.bump();
                let a = self.expr()?;
                self.expect_sym(",")?;
                Ok(Stmt::Out(a, self.expr()?, loc))
            }
            Kw::Randomize => {
                self.bump();
                let e = if self.at_end() { None } else { Some(self.expr()?) };
                Ok(Stmt::Randomize(e, loc))
            }
            Kw::Ink | Kw::Paper | Kw::Bright | Kw::Flash | Kw::Inverse | Kw::Over | Kw::Bold | Kw::Italic => {
                self.bump();
                let a = attr_of(k).unwrap();
                Ok(Stmt::Attr(a, self.expr()?, loc))
            }
            Kw::Plot | Kw::Draw | Kw::Circle => {
                self.bump();
                let (g, what, n) = match k {
                    Kw::Plot => (Graphic::Plot, "PLOT x, y", 2),
                    Kw::Draw => (Graphic::Draw, "DRAW dx, dy (or DRAW dx, dy, angle)", 2),
                    _ => (Graphic::Circle, "CIRCLE x, y, radius", 3),
                };
                // Colour items first: `PLOT INK 2; OVER 1; x, y`.
                let mut attrs = Vec::new();
                while let Tok::Kw(c) = self.tok().clone()
                    && let Some(a) = attr_of(c)
                {
                    let l = self.loc();
                    self.bump();
                    let e = self.expr()?;
                    if matches!(a, Attr::Bold | Attr::Italic) {
                        self.error_at(l, format!("{} is for PRINT: {what} takes INK, PAPER, FLASH, BRIGHT, INVERSE and OVER", if a == Attr::Bold { "BOLD" } else { "ITALIC" }));
                    }
                    attrs.push((a, e));
                    if !self.eat_sym(";") && !self.eat_sym(",") {
                        self.error(format!("expected ; after the colour (as in {} INK 2; ...)", what.split(' ').next().unwrap()))?;
                    }
                }
                let mut args = vec![self.expr()?];
                while self.eat_sym(",") {
                    args.push(self.expr()?);
                }
                let ok = args.len() == n || (g == Graphic::Draw && args.len() == 3);
                if !ok {
                    self.error_at(loc, format!("{what}: {} number{} given", args.len(), if args.len() == 1 { "" } else { "s" }));
                    return Err(());
                }
                Ok(Stmt::Graphics(g, attrs, args, loc))
            }
            Kw::Asm => {
                self.bump();
                match self.bump() {
                    Tok::Asm(lines) => {
                        Ok(Stmt::Asm(lines.into_iter().map(|(t, f, l)| (t, Loc::new(f, l, 1))).collect(), loc))
                    }
                    _ => {
                        self.error_at(loc, "ASM without END ASM".into());
                        Err(())
                    }
                }
            }
            Kw::Sub | Kw::Function => {
                self.error("SUB and FUNCTION are defined at the top level".into())?;
                unreachable!()
            }
            Kw::Static => {
                self.bump();
                if self.eat_kw(Kw::Dim) {
                    return self.dim(loc);
                }
                self.error("expected DIM after STATIC".into())?;
                unreachable!()
            }
            _ => self.unsupported_stmt(k, loc),
        }
    }

    /// Statements of later milestones: parsed over, reported by the
    /// checker (all of them, for `check --compat`).
    fn unsupported_stmt(&mut self, k: Kw, loc: Loc) -> PResult<Stmt> {
        let key = crate::unsupported::statement_key(k);
        let Some(key) = key else {
            let d = Self::describe(self.tok());
            self.error(format!("expected a statement, found {d}"))?;
            unreachable!()
        };
        self.bump();
        if k == Kw::Type
            && let Tok::Ident(name, _) = self.tok().clone()
        {
            self.bump();
            return self.type_decl(name, loc);
        }
        // Block forms skip to their END.
        let end_kw = match k {
            Kw::Type => Some(Kw::Type),
            Kw::Module => Some(Kw::Module),
            _ => None,
        };
        match end_kw {
            Some(e) => {
                while !matches!(self.tok(), Tok::Eof) && !self.end_is(e) {
                    self.bump();
                }
                if self.end_is(e) {
                    self.bump();
                    self.bump();
                }
            }
            None => {
                while !matches!(self.tok(), Tok::Newline | Tok::Eof) && !self.is_sym(":") {
                    self.bump();
                }
            }
        }
        Ok(Stmt::Unsupported(key, loc))
    }

    /// The fields of `TYPE name` up to END TYPE: `name[(bounds)] AS type`,
    /// one or more per line.
    fn type_decl(&mut self, name: String, loc: Loc) -> PResult<Stmt> {
        let mut fields = Vec::new();
        loop {
            match self.tok() {
                Tok::Newline | Tok::Sym(":") => {
                    self.bump();
                    continue;
                }
                Tok::Eof => {
                    self.error_at(loc, format!("TYPE {name} without END TYPE"));
                    return Err(());
                }
                _ => {}
            }
            if self.end_is(Kw::Type) {
                self.bump();
                self.bump();
                break;
            }
            let floc = self.loc();
            let fname = match self.tok().clone() {
                // Keywords are fine as field names (`x.out`).
                Tok::Kw(k) if !matches!(k, Kw::As | Kw::End) => {
                    self.bump();
                    crate::lex::keyword_name(k).to_ascii_lowercase()
                }
                Tok::Ident(n, _) => {
                    self.bump();
                    n
                }
                t => {
                    let d = Self::describe(&t);
                    self.error(format!("in TYPE {name}: expected a field (name AS type) or END TYPE, found {d}"))?;
                    unreachable!()
                }
            };
            let mut bounds = None;
            if self.eat_sym("(") {
                let mut bs = Vec::new();
                loop {
                    let a = self.expr()?;
                    if self.eat_kw(Kw::To) {
                        bs.push((Some(a), self.expr()?));
                    } else {
                        bs.push((None, a));
                    }
                    if !self.eat_sym(",") {
                        break;
                    }
                }
                self.expect_sym(")")?;
                bounds = Some(bs);
            }
            if !self.eat_kw(Kw::As) {
                let d = Self::describe(self.tok());
                self.error(format!("in TYPE {name}: field {fname} needs a type ({fname} AS UByte), found {d}"))?;
            }
            let ty = self.type_name()?;
            fields.push(TField { name: fname, bounds, ty, loc: floc });
        }
        Ok(Stmt::TypeDecl(name, fields, loc))
    }

    fn do_cond(&mut self) -> PResult<Option<(bool, Expr)>> {
        if self.eat_kw(Kw::While) {
            return Ok(Some((false, self.expr()?)));
        }
        if self.eat_kw(Kw::Until) {
            return Ok(Some((true, self.expr()?)));
        }
        Ok(None)
    }

    fn label_ref(&mut self) -> PResult<String> {
        match self.bump() {
            Tok::Int(n) => Ok(n.to_string()),
            Tok::Ident(n, _) => Ok(n),
            t => {
                let d = Self::describe(&t);
                self.error(format!("expected a label or line number, found {d}"))?;
                unreachable!()
            }
        }
    }

    fn if_stmt(&mut self, loc: Loc) -> PResult<Stmt> {
        let cond = self.expr()?;
        let has_then = self.eat_kw(Kw::Then);
        // Block IF: THEN at the end of the line.
        if matches!(self.tok(), Tok::Newline | Tok::Eof) {
            let mut arms = Vec::new();
            let stop = |p: &Parser| p.is_kw(Kw::ElseIf) || p.is_kw(Kw::Else) || p.is_kw(Kw::EndIf) || p.end_is(Kw::If);
            let body = self.block(&stop);
            arms.push((cond, body));
            let mut els = None;
            loop {
                if self.eat_kw(Kw::ElseIf) {
                    let c = self.expr()?;
                    self.eat_kw(Kw::Then);
                    let b = self.block(&stop);
                    arms.push((c, b));
                    continue;
                }
                if self.eat_kw(Kw::Else) {
                    // ELSE IF on one line is ELSEIF.
                    if self.is_kw(Kw::If) && !matches!(self.peek_at(1), Tok::Newline) {
                        self.bump();
                        let c = self.expr()?;
                        self.eat_kw(Kw::Then);
                        if !matches!(self.tok(), Tok::Newline | Tok::Eof) {
                            // `ELSE IF c THEN stmt` on one line: a nested single-line IF.
                            let inner = self.single_if(c, self.loc())?;
                            let rest = self.block(&stop);
                            let mut b = vec![inner];
                            b.extend(rest);
                            els = Some(b);
                            break;
                        }
                        let b = self.block(&stop);
                        arms.push((c, b));
                        continue;
                    }
                    els = Some(self.block(&stop));
                    continue;
                }
                break;
            }
            if self.eat_kw(Kw::EndIf) {
            } else if self.end_is(Kw::If) {
                self.bump();
                self.bump();
            } else {
                self.error_at(loc, "IF without END IF".into());
                return Err(());
            }
            return Ok(Stmt::If(arms, els, loc));
        }
        if !has_then && !self.is_kw(Kw::Goto) {
            let d = Self::describe(self.tok());
            self.error(format!("expected THEN, found {d}"))?;
        }
        self.single_if(cond, loc)
    }

    /// `IF c THEN stmts [ELSE stmts]` on one line (an `END IF` on the
    /// same line ends it).
    fn single_if(&mut self, cond: Expr, loc: Loc) -> PResult<Stmt> {
        let line_stmts = |p: &mut Parser| -> Vec<Stmt> {
            let mut out = Vec::new();
            // THEN 100 = THEN GOTO 100.
            if let Tok::Int(n) = p.tok().clone() {
                let l = p.loc();
                p.bump();
                out.push(Stmt::Goto(n.to_string(), l));
            }
            loop {
                if matches!(p.tok(), Tok::Newline | Tok::Eof) || p.is_kw(Kw::Else) || p.is_kw(Kw::EndIf) || p.end_is(Kw::If) {
                    break;
                }
                if p.eat_sym(":") {
                    continue;
                }
                p.statement(&mut out);
            }
            out
        };
        let then = line_stmts(self);
        let els = if self.eat_kw(Kw::Else) { Some(line_stmts(self)) } else { None };
        if !self.eat_kw(Kw::EndIf) && self.end_is(Kw::If) {
            self.bump();
            self.bump();
        }
        Ok(Stmt::If(vec![(cond, then)], els, loc))
    }

    fn for_stmt(&mut self, loc: Loc) -> PResult<Stmt> {
        let vloc = self.loc();
        let (name, _) = self.ident()?;
        let var = LValue::new(name.clone(), Vec::new(), vloc);
        self.expect_sym("=")?;
        let from = self.expr()?;
        self.expect_kw(Kw::To)?;
        let to = self.expr()?;
        let step = if self.eat_kw(Kw::Step) { Some(self.expr()?) } else { None };
        let body = self.block(&|p: &Parser| p.is_kw(Kw::Next));
        let next_loc = self.loc();
        if !self.eat_kw(Kw::Next) {
            self.error_at(loc, format!("FOR {name} without NEXT"));
            return Err(());
        }
        if let Tok::Ident(n, _) = self.tok().clone() {
            if n != name && !n.eq_ignore_ascii_case(&name) {
                let l = self.loc();
                self.error_at(l, format!("NEXT {n} closes FOR {name}"));
            }
            self.bump();
            if self.is_sym(",") {
                self.error("NEXT with several variables is not supported: one NEXT per FOR".into())?;
            }
        }
        Ok(Stmt::For { var, from, to, step, body, next_loc, loc })
    }

    fn dim(&mut self, loc: Loc) -> PResult<Stmt> {
        // DIM a, b(10) AS T [= e | => {..}] [AT addr]
        let mut vars = Vec::new();
        let mut ty = None;
        // DIM DYNAMIC (a zxc extension): REDIM may change the bounds.
        let dynamic = self.eat_kw(Kw::Dynamic);
        loop {
            let vloc = self.loc();
            if matches!(self.peek_at(1), Tok::Sym("(")) {
                self.soft_callable("an array")?;
            }
            let (name, dollar) = self.ident()?;
            if dollar {
                ty = Some(TypeName::String);
            }
            let bounds = self.bounds()?;
            if dynamic && bounds.is_none() {
                self.error_at(vloc, format!("DIM DYNAMIC {name} needs its first bounds: DIM DYNAMIC {name}(n) (REDIM changes them later)"));
                return Err(());
            }
            vars.push(DimVar { name, bounds, loc: vloc });
            if self.eat_kw(Kw::As) {
                ty = Some(self.type_name()?);
            }
            if !self.eat_sym(",") {
                break;
            }
            // `DIM a AS UByte, b AS Integer`: zxbc rejects it too.
            if ty.is_some() {
                self.error_at(loc, "one DIM gives one type, after the last name: DIM a, b AS UByte (or one DIM for each type)".into());
                return Err(());
            }
        }
        let mut init = None;
        if self.eat_sym("=") {
            init = Some(Init::Expr(self.expr()?));
        } else if self.eat_sym("=>") {
            init = Some(self.init_list()?);
        }
        let mut at = None;
        if self.eat_kw(Kw::At) {
            at = Some(self.expr()?);
        }
        if init.is_none() && self.eat_sym("=") {
            init = Some(Init::Expr(self.expr()?));
        }
        Ok(Stmt::Dim(Dim { vars, ty, init, at, at_label: None, dynamic }, loc))
    }

    /// `(a [TO b], ...)` after an array's name, if there.
    fn bounds(&mut self) -> PResult<Option<Vec<(Option<Expr>, Expr)>>> {
        if !self.eat_sym("(") {
            return Ok(None);
        }
        let mut bs = Vec::new();
        loop {
            let a = self.expr()?;
            if self.eat_kw(Kw::To) {
                let b = self.expr()?;
                bs.push((Some(a), b));
            } else {
                bs.push((None, a));
            }
            if !self.eat_sym(",") {
                break;
            }
        }
        self.expect_sym(")")?;
        Ok(Some(bs))
    }

    /// `LOAD|SAVE|VERIFY name CODE [start[, length]] | SCREEN$`.
    fn tape(&mut self, k: Kw, loc: Loc) -> PResult<Stmt> {
        let op = match k {
            Kw::Load => TapeOp::Load,
            Kw::Save => TapeOp::Save,
            _ => TapeOp::Verify,
        };
        let name = self.expr()?;
        let data = match self.tok().clone() {
            Tok::Ident(n, true) if n.eq_ignore_ascii_case("SCREEN") => {
                self.bump();
                TapeData::Screen
            }
            Tok::Ident(n, false) if n.eq_ignore_ascii_case("CODE") => {
                self.bump();
                let mut start = None;
                let mut len = None;
                if !self.at_end() {
                    start = Some(self.expr()?);
                    if self.eat_sym(",") {
                        len = Some(self.expr()?);
                    }
                }
                TapeData::Code(start, len)
            }
            _ => {
                let w = match op {
                    TapeOp::Load => "LOAD",
                    TapeOp::Save => "SAVE",
                    TapeOp::Verify => "VERIFY",
                };
                self.error(format!("{w} takes a name and CODE [start[, length]] or SCREEN$ (a BASIC program or DATA arrays cannot be moved from a compiled program)"))?;
                unreachable!()
            }
        };
        if op == TapeOp::Save && matches!(data, TapeData::Code(None, _)) {
            self.error_at(loc, "SAVE name CODE needs the start address and the length: SAVE \"name\" CODE start, length".into());
            return Err(());
        }
        if op == TapeOp::Save && matches!(data, TapeData::Code(Some(_), None)) {
            self.error_at(loc, "SAVE name CODE needs the length too: SAVE \"name\" CODE start, length".into());
            return Err(());
        }
        Ok(Stmt::Tape(op, name, data, loc))
    }

    /// `REDIM [PRESERVE] a(bounds) [AS type], ...`.
    fn redim(&mut self, loc: Loc) -> PResult<Stmt> {
        let preserve = matches!(self.tok(), Tok::Ident(n, false) if n.eq_ignore_ascii_case("PRESERVE"));
        if preserve {
            self.bump();
        }
        let mut vars = Vec::new();
        loop {
            let vloc = self.loc();
            let (name, _) = self.ident()?;
            let Some(bounds) = self.bounds()? else {
                self.error_at(vloc, format!("REDIM {name} needs the new bounds: REDIM {name}(n)"));
                return Err(());
            };
            vars.push(DimVar { name, bounds: Some(bounds), loc: vloc });
            if self.eat_kw(Kw::As) {
                // The type is the DIM's; it may be repeated.
                self.type_name()?;
            }
            if !self.eat_sym(",") {
                break;
            }
        }
        Ok(Stmt::Redim(preserve, vars, loc))
    }

    /// `ERASE a, ...`.
    fn erase(&mut self, loc: Loc) -> PResult<Stmt> {
        let mut names = Vec::new();
        loop {
            let l = self.loc();
            let (name, _) = self.ident()?;
            names.push((name, l));
            if !self.eat_sym(",") {
                break;
            }
        }
        Ok(Stmt::Erase(names, loc))
    }

    fn init_list(&mut self) -> PResult<Init> {
        let loc = self.loc();
        self.expect_sym("{")?;
        let mut items = Vec::new();
        loop {
            while matches!(self.tok(), Tok::Newline) {
                self.bump();
            }
            if self.is_sym("}") {
                break;
            }
            if self.is_sym("{") {
                items.push(self.init_list()?);
            } else {
                items.push(Init::Expr(self.expr()?));
            }
            while matches!(self.tok(), Tok::Newline) {
                self.bump();
            }
            if !self.eat_sym(",") {
                break;
            }
        }
        while matches!(self.tok(), Tok::Newline) {
            self.bump();
        }
        self.expect_sym("}")?;
        Ok(Init::List(items, loc))
    }

    fn print(&mut self, loc: Loc) -> PResult<Stmt> {
        let mut items = Vec::new();
        while !self.at_end() {
            if self.eat_sym(";") {
                items.push(PrintItem::Semi);
                continue;
            }
            if self.eat_sym(",") {
                items.push(PrintItem::Comma);
                continue;
            }
            // A PRINT-item keyword alone (`PRINT ink`): the item, not a
            // variable of that name (M10b).
            if let Tok::Kw(k) = self.tok().clone()
                && crate::lex::soft(k)
                && matches!(self.peek_at(1), Tok::Newline | Tok::Eof | Tok::Sym(":" | ";" | ","))
            {
                let w = self.token().word.clone().unwrap_or_default();
                let kn = crate::lex::keyword_name(k);
                self.error(format!("{kn} starts a PRINT item here ({kn} and its value); to print a variable named {w}, write ({w})"))?;
            }
            if self.eat_kw(Kw::At) {
                let r = self.expr()?;
                self.expect_sym(",")?;
                let c = self.expr()?;
                items.push(PrintItem::At(r, c));
                continue;
            }
            if self.eat_kw(Kw::Tab) {
                items.push(PrintItem::Tab(self.expr()?));
                continue;
            }
            if let Tok::Kw(k) = self.tok()
                && let Some(a) = attr_of(*k)
            {
                self.bump();
                items.push(PrintItem::Attr(a, self.expr()?));
                continue;
            }
            items.push(PrintItem::Expr(self.expr()?));
        }
        Ok(Stmt::Print(items, loc))
    }

    // ------------------------------------------------------------ subs

    fn conv(&mut self) -> Conv {
        if self.eat_kw(Kw::Fastcall) {
            Conv::Fastcall
        } else if self.eat_kw(Kw::Stdcall) {
            Conv::Stdcall
        } else {
            Conv::Default
        }
    }

    fn params(&mut self) -> PResult<Vec<Param>> {
        let mut ps = Vec::new();
        if !self.eat_sym("(") {
            return Ok(ps);
        }
        if self.eat_sym(")") {
            return Ok(ps);
        }
        loop {
            let loc = self.loc();
            let mut byref = false;
            let mut byval = false;
            if self.eat_kw(Kw::ByRef) {
                byref = true;
            } else {
                byval = self.eat_kw(Kw::ByVal);
            }
            // Keywords are fine as names here (contract parameters: `out`).
            let (name, dollar) = match self.tok().clone() {
                Tok::Kw(k) if !matches!(k, Kw::As) => {
                    self.bump();
                    (crate::lex::keyword_name(k).to_ascii_lowercase(), false)
                }
                _ => self.ident()?,
            };
            let mut array = false;
            if self.eat_sym("(") {
                self.expect_sym(")")?;
                array = true;
                if byval {
                    // zxbc: "Array parameter 'y' must be passed ByRef".
                    self.error_at(loc, format!("array parameter {name} is passed by reference: leave out BYVAL"));
                }
                byref = true;
            }
            let mut ty = if dollar { Some(TypeName::String) } else { None };
            if self.eat_kw(Kw::As) {
                ty = Some(self.type_name()?);
            }
            // `= default`: parsed, then reported as unsupported by the
            // checker.
            let optional = self.eat_sym("=");
            let default = if optional { Some(self.expr()?) } else { None };
            ps.push(Param { name, ty, byref, array, optional, default, loc });
            if !self.eat_sym(",") {
                break;
            }
        }
        self.expect_sym(")")?;
        Ok(ps)
    }

    fn func_def(&mut self) -> PResult<FuncDef> {
        let loc = self.loc();
        let is_function = self.bump() == Tok::Kw(Kw::Function);
        let mut conv = self.conv();
        self.soft_callable(if is_function { "a FUNCTION" } else { "a SUB" })?;
        let (name, dollar) = self.ident()?;
        if conv == Conv::Default {
            conv = self.conv();
        }
        let params = self.params()?;
        let mut ret = if dollar { Some(TypeName::String) } else { None };
        if is_function && self.eat_kw(Kw::As) {
            ret = Some(self.type_name()?);
        }
        let end = if is_function { Kw::Function } else { Kw::Sub };
        let body = self.block(&|p: &Parser| p.end_is(end));
        let end_loc = self.loc();
        if self.end_is(end) {
            self.bump();
            self.bump();
        } else {
            let w = if is_function { "FUNCTION" } else { "SUB" };
            self.error_at(loc, format!("{w} {name} without END {w}"));
            return Err(());
        }
        Ok(FuncDef { name, is_function, params, ret, dollar, conv, body, loc, end_loc })
    }

    fn declare(&mut self) -> PResult<Item> {
        let loc = self.loc();
        self.bump();
        if self.eat_kw(Kw::Extern) {
            // DECLARE EXTERN name[(bounds)] AS type AT "label"
            let (name, dollar) = self.ident()?;
            let mut bounds = None;
            if self.eat_sym("(") {
                let mut bs = Vec::new();
                // `name()`: a table of unknown length (its name is its
                // address).
                if self.eat_sym(")") {
                    bounds = Some(bs);
                    let ty = if self.eat_kw(Kw::As) { self.type_name()? } else { TypeName::UByte };
                    self.expect_kw(Kw::At)?;
                    let label = match self.bump() {
                        Tok::Str(s) => String::from_utf8_lossy(&s).into_owned(),
                        _ => {
                            self.error_at(loc, "DECLARE EXTERN ... AT \"label\"".into());
                            return Err(());
                        }
                    };
                    return Ok(Item::Extern(name, bounds, ty, label, loc));
                }
                loop {
                    let a = self.expr()?;
                    if self.eat_kw(Kw::To) {
                        let b = self.expr()?;
                        bs.push((Some(a), b));
                    } else {
                        bs.push((None, a));
                    }
                    if !self.eat_sym(",") {
                        break;
                    }
                }
                self.expect_sym(")")?;
                bounds = Some(bs);
            }
            let ty = if self.eat_kw(Kw::As) {
                self.type_name()?
            } else if dollar {
                TypeName::String
            } else {
                self.error("DECLARE EXTERN needs AS type".into())?;
                unreachable!()
            };
            self.expect_kw(Kw::At)?;
            let label = match self.bump() {
                Tok::Str(s) => String::from_utf8_lossy(&s).into_owned(),
                _ => {
                    self.error_at(loc, "DECLARE EXTERN ... AT \"label\"".into());
                    return Err(());
                }
            };
            return Ok(Item::Extern(name, bounds, ty, label, loc));
        }
        let is_function = match self.bump() {
            Tok::Kw(Kw::Function) => true,
            Tok::Kw(Kw::Sub) => false,
            _ => {
                self.error_at(loc, "expected SUB, FUNCTION or EXTERN after DECLARE".into());
                return Err(());
            }
        };
        let mut conv = self.conv();
        let (name, dollar) = self.ident()?;
        if conv == Conv::Default {
            conv = self.conv();
        }
        let params = self.params()?;
        let mut ret = if dollar { Some(TypeName::String) } else { None };
        if is_function && self.eat_kw(Kw::As) {
            ret = Some(self.type_name()?);
        }
        let mut contract = None;
        if self.eat_kw(Kw::Contract) {
            match self.bump() {
                Tok::Str(s) => contract = Some(String::from_utf8_lossy(&s).into_owned()),
                _ => {
                    self.error_at(loc, "CONTRACT needs the contract text in quotes".into());
                    return Err(());
                }
            }
        }
        Ok(Item::Declare(Declare { name, is_function, params, ret, dollar, conv, contract, loc }))
    }

    // ------------------------------------------------------------ expressions

    /// `(` arguments `)`: expressions or `a TO b` ranges.
    fn args(&mut self) -> PResult<Vec<Arg>> {
        self.expect_sym("(")?;
        let mut v = Vec::new();
        if self.eat_sym(")") {
            return Ok(v);
        }
        loop {
            if self.eat_kw(Kw::To) {
                let b = if self.is_sym(")") || self.is_sym(",") { None } else { Some(self.expr()?) };
                v.push(Arg::Range(None, b));
            } else {
                // Types as first arguments: PEEK(UInteger, a), CAST(Byte, x).
                let rec_ptr = matches!(self.tok(), Tok::Ident(_, false))
                    && matches!(self.peek_at(1), Tok::Ident(p, false) if p.eq_ignore_ascii_case("PTR"));
                if let Tok::Kw(k) = self.tok()
                    && type_kw(*k).is_some()
                {
                    let l = self.loc();
                    let t = self.type_name()?;
                    v.push(Arg::E(Expr::Name(format!("\u{0}{}", type_name_str(t)), l)));
                } else if rec_ptr {
                    // CAST(sprite PTR, a): a record's address is a UInteger.
                    let l = self.loc();
                    self.type_name()?;
                    v.push(Arg::E(Expr::Name("\u{0}UInteger".into(), l)));
                } else {
                    let a = self.expr()?;
                    if self.eat_kw(Kw::To) {
                        let b = if self.is_sym(")") || self.is_sym(",") { None } else { Some(self.expr()?) };
                        v.push(Arg::Range(Some(a), b));
                    } else {
                        v.push(Arg::E(a));
                    }
                }
            }
            if !self.eat_sym(",") {
                break;
            }
        }
        self.expect_sym(")")?;
        Ok(v)
    }

    pub(crate) fn expr(&mut self) -> PResult<Expr> {
        self.or()
    }

    /// Continue an expression whose first operand is already parsed.
    fn expr_rest(&mut self, first: Expr) -> PResult<Expr> {
        // Rebuild through the levels: treat `first` as a primary.
        self.pending = Some(first);
        self.or()
    }

    fn bin_level(&mut self, ops: &[(Tok, BinOp)], next: fn(&mut Self) -> PResult<Expr>) -> PResult<Expr> {
        let mut l = next(self)?;
        'outer: loop {
            for (t, op) in ops {
                if self.tok() == t {
                    let loc = self.loc();
                    self.bump();
                    let r = next(self)?;
                    l = Expr::Binary(*op, Box::new(l), Box::new(r), loc);
                    continue 'outer;
                }
            }
            return Ok(l);
        }
    }

    fn or(&mut self) -> PResult<Expr> {
        self.bin_level(&[(Tok::Kw(Kw::Or), BinOp::Or)], Self::and)
    }

    fn and(&mut self) -> PResult<Expr> {
        self.bin_level(&[(Tok::Kw(Kw::And), BinOp::And)], Self::xor)
    }

    fn xor(&mut self) -> PResult<Expr> {
        self.bin_level(&[(Tok::Kw(Kw::Xor), BinOp::Xor)], Self::not)
    }

    fn not(&mut self) -> PResult<Expr> {
        if self.pending.is_none() && self.is_kw(Kw::Not) {
            let loc = self.loc();
            self.bump();
            let e = self.not()?;
            return Ok(Expr::Unary(UnOp::Not, Box::new(e), loc));
        }
        self.cmp()
    }

    fn cmp(&mut self) -> PResult<Expr> {
        self.bin_level(
            &[
                (Tok::Sym("="), BinOp::Eq),
                (Tok::Sym("<>"), BinOp::Ne),
                (Tok::Sym("<"), BinOp::Lt),
                (Tok::Sym("<="), BinOp::Le),
                (Tok::Sym(">"), BinOp::Gt),
                (Tok::Sym(">="), BinOp::Ge),
            ],
            Self::bor,
        )
    }

    fn bor(&mut self) -> PResult<Expr> {
        self.bin_level(&[(Tok::Kw(Kw::BOr), BinOp::BOr)], Self::band)
    }

    fn band(&mut self) -> PResult<Expr> {
        self.bin_level(&[(Tok::Kw(Kw::BAnd), BinOp::BAnd), (Tok::Kw(Kw::BXor), BinOp::BXor)], Self::shift)
    }

    fn shift(&mut self) -> PResult<Expr> {
        self.bin_level(&[(Tok::Kw(Kw::Shl), BinOp::Shl), (Tok::Kw(Kw::Shr), BinOp::Shr)], Self::bnot)
    }

    fn bnot(&mut self) -> PResult<Expr> {
        if self.pending.is_none() && self.is_kw(Kw::BNot) {
            let loc = self.loc();
            self.bump();
            let e = self.bnot()?;
            return Ok(Expr::Unary(UnOp::BNot, Box::new(e), loc));
        }
        self.add()
    }

    fn add(&mut self) -> PResult<Expr> {
        self.bin_level(&[(Tok::Sym("+"), BinOp::Add), (Tok::Sym("-"), BinOp::Sub)], Self::modulo)
    }

    fn modulo(&mut self) -> PResult<Expr> {
        self.bin_level(&[(Tok::Kw(Kw::Mod), BinOp::Mod)], Self::mul)
    }

    fn mul(&mut self) -> PResult<Expr> {
        self.bin_level(&[(Tok::Sym("*"), BinOp::Mul), (Tok::Sym("/"), BinOp::Div)], Self::unary)
    }

    fn unary(&mut self) -> PResult<Expr> {
        if self.pending.is_none() {
            let loc = self.loc();
            if self.eat_sym("-") {
                let e = self.unary()?;
                return Ok(Expr::Unary(UnOp::Neg, Box::new(e), loc));
            }
            if self.eat_sym("+") {
                let e = self.unary()?;
                return Ok(Expr::Unary(UnOp::Plus, Box::new(e), loc));
            }
        }
        self.power()
    }

    /// The operand of a function called without parentheses: a primary,
    /// signs allowed (`ABS -3`).
    fn prefix_operand(&mut self) -> PResult<Expr> {
        let loc = self.loc();
        if self.eat_sym("-") {
            let e = self.prefix_operand()?;
            return Ok(Expr::Unary(UnOp::Neg, Box::new(e), loc));
        }
        if self.eat_sym("+") {
            let e = self.prefix_operand()?;
            return Ok(Expr::Unary(UnOp::Plus, Box::new(e), loc));
        }
        self.primary()
    }

    /// Can the current token start an operand (after a function name
    /// without parentheses)?
    fn starts_operand(&self) -> bool {
        match self.tok() {
            Tok::Int(_) | Tok::Float(..) | Tok::Str(_) | Tok::Ident(..) => true,
            Tok::Sym(s) => matches!(*s, "(" | "@" | "-" | "+"),
            _ => false,
        }
    }

    fn power(&mut self) -> PResult<Expr> {
        let base = self.primary()?;
        if self.is_sym("^") {
            let loc = self.loc();
            self.bump();
            // Right associative; the exponent may be negated.
            let e = self.unary()?;
            return Ok(Expr::Binary(BinOp::Pow, Box::new(base), Box::new(e), loc));
        }
        Ok(base)
    }

    fn primary(&mut self) -> PResult<Expr> {
        if let Some(e) = self.pending.take() {
            return Ok(e);
        }
        self.soft_name();
        let loc = self.loc();
        let e = match self.tok().clone() {
            Tok::Int(v) => {
                self.bump();
                Expr::Int(v, loc)
            }
            Tok::Float(v, _) => {
                self.bump();
                Expr::Float(v, loc)
            }
            Tok::Str(s) => {
                self.bump();
                Expr::Str(s, loc)
            }
            Tok::Sym("(") => {
                self.bump();
                let e = self.expr()?;
                self.expect_sym(")")?;
                e
            }
            Tok::Sym("@") => {
                self.bump();
                let (name, _) = self.ident()?;
                let inner = if self.is_sym("(") {
                    let a = self.args()?;
                    Expr::Index(name, a, loc)
                } else {
                    Expr::Name(name, loc)
                };
                let inner = self.field_path(inner)?;
                return Ok(Expr::AddrOf(Box::new(inner), loc));
            }
            Tok::Ident(name, _) => {
                self.bump();
                let e = if self.is_sym("(") {
                    let a = self.args()?;
                    Expr::Index(name, a, loc)
                } else if is_prefix_function(&name) && self.starts_operand() {
                    // Sinclair style, `LEN a$`, `CHR$ 65`, `PEEK 23672`:
                    // the operand binds tighter than any binary operator
                    // (`PEEK 40000 + 1` is `PEEK(40000) + 1`; settled by
                    // experiment, basic_oracle.rs).
                    let a = self.prefix_operand()?;
                    Expr::Index(name, vec![Arg::E(a)], loc)
                } else {
                    Expr::Name(name, loc)
                };
                self.field_path(e)?
            }
            Tok::Kw(k) => {
                // Keywords that are also functions in expressions.
                match k {
                    Kw::String => {
                        self.bump();
                        Expr::Name("STRING".into(), loc)
                    }
                    _ => {
                        if let Some(key) = crate::unsupported::expr_keyword_key(k) {
                            self.bump();
                            if self.is_sym("(") {
                                let _ = self.args();
                            }
                            return Ok(Expr::Name(format!("\u{1}{key}"), loc));
                        }
                        let d = Self::describe(self.tok());
                        self.error(format!("expected an expression, found {d}"))?;
                        unreachable!()
                    }
                }
            }
            t => {
                let d = Self::describe(&t);
                self.error(format!("expected an expression, found {d}"))?;
                unreachable!()
            }
        };
        // A slice after a call or a literal: f(x)(1 TO 3), "abc"(1).
        if self.is_sym("(") && matches!(e, Expr::Index(..) | Expr::Str(..)) {
            let l = self.loc();
            let a = self.args()?;
            return Ok(match a.as_slice() {
                [Arg::Range(x, y)] => {
                    Expr::Slice(Box::new(e), x.clone().map(Box::new), y.clone().map(Box::new), l)
                }
                [Arg::E(x)] => Expr::Slice(Box::new(e), Some(Box::new(x.clone())), Some(Box::new(x.clone())), l),
                _ => {
                    self.error_at(l, "a string slice takes one range".into());
                    return Err(());
                }
            });
        }
        Ok(e)
    }
}

pub fn attr_of(k: Kw) -> Option<Attr> {
    Some(match k {
        Kw::Ink => Attr::Ink,
        Kw::Paper => Attr::Paper,
        Kw::Bright => Attr::Bright,
        Kw::Flash => Attr::Flash,
        Kw::Inverse => Attr::Inverse,
        Kw::Over => Attr::Over,
        Kw::Bold => Attr::Bold,
        Kw::Italic => Attr::Italic,
        _ => return None,
    })
}

pub fn type_name_str(t: TypeName) -> &'static str {
    match t {
        TypeName::Byte => "Byte",
        TypeName::UByte => "UByte",
        TypeName::Integer => "Integer",
        TypeName::UInteger => "UInteger",
        TypeName::Long => "Long",
        TypeName::ULong => "ULong",
        TypeName::Fixed => "Fixed",
        TypeName::Float => "Float",
        TypeName::String => "String",
        TypeName::Record(_) | TypeName::RecPtr(_) => "TYPE",
    }
}

pub fn type_from_str(s: &str) -> Option<TypeName> {
    Some(match s {
        "Byte" => TypeName::Byte,
        "UByte" => TypeName::UByte,
        "Integer" => TypeName::Integer,
        "UInteger" => TypeName::UInteger,
        "Long" => TypeName::Long,
        "ULong" => TypeName::ULong,
        "Fixed" => TypeName::Fixed,
        "Float" => TypeName::Float,
        "String" => TypeName::String,
        _ => return None,
    })
}

/// Built-in functions of one argument that may be called without
/// parentheses, as in Sinclair BASIC (zxbc accepts them so).
fn is_prefix_function(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "LEN", "CHR", "CODE", "PEEK", "USR", "STR", "IN", "ABS", "SGN", "INT", "SQR", "SIN", "COS", "TAN", "ASN", "ACS",
        "ATN", "LN", "EXP", "VAL",
    ];
    NAMES.iter().any(|n| n.eq_ignore_ascii_case(name))
}
