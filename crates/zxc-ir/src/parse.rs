//! Reading the IR's text form (see [`crate::print`]). Errors carry the
//! 1-based line.

use crate::*;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Val(u32),
    Blk(u32),
    Slot(u32),
    Var(u32),
    Sym(String),
    LocT(u32, u32, u32),
    Scope(u32),
    Num(i64),
    Str(String),
    P(char),
    Arrow,
}

fn lex(line: &str) -> Result<Vec<Tok>, String> {
    let b = line.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    let num = |i: &mut usize| -> Result<i64, String> {
        let s = *i;
        if b[*i] == b'-' || b[*i] == b'+' {
            *i += 1;
        }
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        line[s..*i].parse::<i64>().map_err(|_| format!("bad number '{}'", &line[s..*i]))
    };
    while i < b.len() {
        let c = b[i];
        match c {
            b' ' | b'\t' => i += 1,
            b';' => break,
            b'%' | b'$' | b'!' | b'#' => {
                i += 1;
                let n = num(&mut i)? as u32;
                out.push(match c {
                    b'%' => Tok::Val(n),
                    b'$' => Tok::Slot(n),
                    b'!' => Tok::Var(n),
                    _ => Tok::Scope(n),
                });
            }
            b'@' => {
                i += 1;
                if i < b.len() && b[i].is_ascii_digit() {
                    let f = num(&mut i)? as u32;
                    let mut parts = [f, 0, 0];
                    for p in parts.iter_mut().skip(1) {
                        if b.get(i) != Some(&b':') {
                            return Err("location: expected @file:line:col".into());
                        }
                        i += 1;
                        *p = num(&mut i)? as u32;
                    }
                    out.push(Tok::LocT(parts[0], parts[1], parts[2]));
                } else {
                    let s = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
                        i += 1;
                    }
                    if s == i {
                        return Err("expected a name after '@'".into());
                    }
                    out.push(Tok::Sym(line[s..i].to_string()));
                }
            }
            b'"' => {
                i += 1;
                let mut v = Vec::new();
                loop {
                    let Some(&ch) = b.get(i) else { return Err("unterminated string".into()) };
                    i += 1;
                    match ch {
                        b'"' => break,
                        b'\\' => {
                            let e = *b.get(i).ok_or("bad escape")?;
                            i += 1;
                            match e {
                                b'x' => {
                                    let h = line.get(i..i + 2).ok_or("bad \\x escape")?;
                                    v.push(u8::from_str_radix(h, 16).map_err(|_| "bad \\x escape")?);
                                    i += 2;
                                }
                                b'n' => v.push(b'\n'),
                                other => v.push(other),
                            }
                        }
                        other => v.push(other),
                    }
                }
                out.push(Tok::Str(String::from_utf8(v).map_err(|_| "string is not UTF-8")?));
            }
            b'-' if b.get(i + 1) == Some(&b'>') => {
                out.push(Tok::Arrow);
                i += 2;
            }
            b'0'..=b'9' | b'-' | b'+' => out.push(Tok::Num(num(&mut i)?)),
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b':' | b'=' | b'*' => {
                out.push(Tok::P(c as char));
                i += 1;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let s = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
                    i += 1;
                }
                let w = &line[s..i];
                if let Some(n) = w.strip_prefix('b').and_then(|r| r.parse::<u32>().ok()) {
                    out.push(Tok::Blk(n));
                } else {
                    out.push(Tok::Word(w.to_string()));
                }
            }
            _ => return Err(format!("unexpected character '{}'", c as char)),
        }
    }
    Ok(out)
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn next(&mut self) -> Result<Tok, String> {
        let t = self.t.get(self.i).cloned().ok_or("unexpected end of line")?;
        self.i += 1;
        Ok(t)
    }
    fn is(&self, c: char) -> bool {
        self.peek() == Some(&Tok::P(c))
    }
    fn eat(&mut self, c: char) -> bool {
        if self.is(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.eat(c) { Ok(()) } else { Err(format!("expected '{c}', found {:?}", self.peek())) }
    }
    fn word(&mut self) -> Result<String, String> {
        match self.next()? {
            Tok::Word(w) => Ok(w),
            t => Err(format!("expected a word, found {t:?}")),
        }
    }
    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Word(x)) if x == w)
    }
    fn eat_word(&mut self, w: &str) -> bool {
        if self.is_word(w) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn num(&mut self) -> Result<i64, String> {
        match self.next()? {
            Tok::Num(n) => Ok(n),
            t => Err(format!("expected a number, found {t:?}")),
        }
    }
    fn string(&mut self) -> Result<String, String> {
        match self.next()? {
            Tok::Str(s) => Ok(s),
            t => Err(format!("expected a string, found {t:?}")),
        }
    }
    fn sym(&mut self) -> Result<String, String> {
        match self.next()? {
            Tok::Sym(s) => Ok(s),
            t => Err(format!("expected @name, found {t:?}")),
        }
    }
    fn val(&mut self) -> Result<Value, String> {
        match self.next()? {
            Tok::Val(n) => Ok(Value(n)),
            t => Err(format!("expected %value, found {t:?}")),
        }
    }
    fn ty(&mut self) -> Result<Ty, String> {
        let w = self.word()?;
        Ty::from_name(&w).ok_or_else(|| format!("unknown type '{w}'"))
    }
    fn vals(&mut self) -> Result<Vec<Value>, String> {
        self.expect('(')?;
        let mut v = Vec::new();
        if self.eat(')') {
            return Ok(v);
        }
        loop {
            v.push(self.val()?);
            if self.eat(')') {
                return Ok(v);
            }
            self.expect(',')?;
        }
    }
    fn target(&mut self) -> Result<Target, String> {
        let b = match self.next()? {
            Tok::Blk(n) => BlockId(n),
            t => return Err(format!("expected a block, found {t:?}")),
        };
        let args = if self.is('(') { self.vals()? } else { Vec::new() };
        Ok(Target { block: b, args })
    }
    fn sig(&mut self) -> Result<(Vec<Ty>, Option<Ty>), String> {
        self.expect('(')?;
        let mut ps = Vec::new();
        if !self.eat(')') {
            loop {
                ps.push(self.ty()?);
                if self.eat(')') {
                    break;
                }
                self.expect(',')?;
            }
        }
        let ret = if self.peek() == Some(&Tok::Arrow) {
            self.i += 1;
            Some(self.ty()?)
        } else {
            None
        };
        Ok((ps, ret))
    }
    /// Optional `@f:l:c` and `#scope` at the end.
    fn loc(&mut self) -> Result<(Loc, u32), String> {
        let mut loc = Loc::NONE;
        let mut scope = 0;
        if let Some(Tok::LocT(f, l, c)) = self.peek().cloned() {
            self.i += 1;
            loc = Loc::new(f, l, c);
        }
        if let Some(Tok::Scope(s)) = self.peek().cloned() {
            self.i += 1;
            scope = s;
        }
        Ok((loc, scope))
    }
    fn end(&self) -> Result<(), String> {
        if self.i == self.t.len() { Ok(()) } else { Err(format!("unexpected {:?}", self.t[self.i])) }
    }
    fn offset(&mut self) -> Result<i32, String> {
        if let Some(Tok::Num(n)) = self.peek().cloned() {
            self.i += 1;
            return Ok(n as i32);
        }
        Ok(0)
    }
}

/// Parse a module.
pub fn module(text: &str) -> Result<Module, String> {
    let mut m = Module::default();
    let mut cur: Option<Function> = None;
    let mut cur_block: Option<usize> = None;
    for (ln, line) in text.lines().enumerate() {
        let err = |e: String| format!("line {}: {e}", ln + 1);
        let toks = lex(line).map_err(err)?;
        if toks.is_empty() {
            continue;
        }
        let mut p = P { t: toks, i: 0 };
        if let Some(f) = cur.as_mut() {
            if p.eat('}') {
                let mut f = cur.take().unwrap();
                fix_types(&mut f);
                m.functions.push(f);
                cur_block = None;
                continue;
            }
            body_line(f, &mut p, &mut cur_block).map_err(err)?;
            continue;
        }
        let w = p.word().map_err(err)?;
        match w.as_str() {
            "file" => {
                let _ = p.num().map_err(err)?;
                let path = p.string().map_err(err)?;
                let lang = p.word().map_err(err)?;
                let lang = Lang::from_id(&lang).ok_or_else(|| err(format!("unknown language {lang}")))?;
                m.files.push(SrcFile { path, lang });
            }
            "type" => {
                let _ = p.num().map_err(err)?;
                let rest = line.find('{').map(|i| &line[i..]).ok_or_else(|| err("expected JSON".into()))?;
                let j = zxc_debug::json::Json::parse(rest).map_err(err)?;
                m.types.push(zxc_debug::parse_type(&j).map_err(err)?);
            }
            "global" => m.globals.push(global(&mut p).map_err(err)?),
            "extern" => {
                let name = p.sym().map_err(err)?;
                let (params, ret) = p.sig().map_err(err)?;
                let mut e = Extern { symbol: name.clone(), name, params, ret, contract: None, ret_bool: false };
                while p.peek().is_some() {
                    match p.word().map_err(err)?.as_str() {
                        "sym" => e.symbol = p.string().map_err(err)?,
                        "bool" => e.ret_bool = true,
                        "contract" => e.contract = Some(p.string().map_err(err)?),
                        o => return Err(err(format!("unknown extern attribute {o}"))),
                    }
                }
                m.externs.push(e);
            }
            "func" => {
                let name = p.sym().map_err(err)?;
                let (params, ret) = p.sig().map_err(err)?;
                let mut f = Function {
                    name: name.clone(),
                    symbol: format!("_{name}"),
                    params,
                    ret,
                    blocks: Vec::new(),
                    vtypes: Vec::new(),
                    slots: Vec::new(),
                    vars: Vec::new(),
                    scopes: vec![IrScope { parent: None, inlined: None }],
                    attrs: FnAttrs::default(),
                    loc: Loc::NONE,
                    dbg_ty: None,
                };
                loop {
                    if p.eat('{') {
                        break;
                    }
                    if let Some(Tok::LocT(..)) = p.peek() {
                        f.loc = p.loc().map_err(err)?.0;
                        continue;
                    }
                    match p.word().map_err(err)?.as_str() {
                        "sym" => f.symbol = p.string().map_err(err)?,
                        "internal" => f.attrs.internal = true,
                        "bool" => f.attrs.ret_bool = true,
                        "interrupt" => f.attrs.interrupt = true,
                        "noinline" => f.attrs.noinline = true,
                        "cold" => f.attrs.cold = true,
                        "section" => f.attrs.section = p.string().map_err(err)?,
                        "stdcall" => f.attrs.conv = CallConv::Stdcall,
                        "fastcall" => f.attrs.conv = CallConv::Fastcall,
                        "asm_pops" => f.attrs.asm_pops = true,
                        "dbgty" => f.dbg_ty = Some(p.num().map_err(err)? as u32),
                        o => return Err(err(format!("unknown function attribute {o}"))),
                    }
                }
                cur = Some(f);
            }
            o => return Err(err(format!("unknown top-level item '{o}'"))),
        }
    }
    if cur.is_some() {
        return Err("unterminated function (missing '}')".into());
    }
    Ok(m)
}

fn global(p: &mut P) -> Result<Global, String> {
    let name = p.sym()?;
    p.expect(':')?;
    let mut g = Global {
        symbol: format!("_{name}"),
        name,
        size: 0,
        align: 1,
        init: None,
        konst: false,
        volatile: false,
        internal: false,
        dbg: None,
        external: false,
    };
    loop {
        if p.eat('=') {
            break;
        }
        match p.word()?.as_str() {
            "size" => g.size = p.num()? as u16,
            "align" => g.align = p.num()? as u16,
            "sym" => g.symbol = p.string()?,
            "const" => g.konst = true,
            "volatile" => g.volatile = true,
            "internal" => g.internal = true,
            "external" => g.external = true,
            "dbg" => {
                let t = p.num()? as u32;
                let (l, _) = p.loc()?;
                g.dbg = Some((t, l));
            }
            o => return Err(format!("unknown global attribute {o}")),
        }
    }
    if p.eat_word("zero") {
        p.end()?;
        return Ok(g);
    }
    p.expect('{')?;
    let mut items = Vec::new();
    if !p.eat('}') {
        loop {
            match p.word()?.as_str() {
                "bytes" => {
                    let h = p.string()?;
                    if h.len() % 2 != 0 {
                        return Err("bytes: odd number of hex digits".into());
                    }
                    let v = (0..h.len() / 2)
                        .map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).map_err(|_| format!("bad byte in '{h}'")))
                        .collect::<Result<Vec<u8>, String>>()?;
                    items.push(Init::Bytes(v));
                }
                "addr" => {
                    let n = p.sym()?;
                    let o = p.offset()?;
                    items.push(Init::Addr(n, o));
                }
                "zero" => items.push(Init::Zero(p.num()? as u16)),
                o => return Err(format!("unknown initialiser {o}")),
            }
            if p.eat('}') {
                break;
            }
            p.expect(',')?;
        }
    }
    g.init = Some(items);
    p.end()?;
    Ok(g)
}

fn ensure(f: &mut Function, v: Value, t: Ty) {
    while f.vtypes.len() <= v.0 as usize {
        f.vtypes.push(Ty::I8);
    }
    f.vtypes[v.0 as usize] = t;
}

/// Results whose type is known only from their operands (none at present:
/// every definition names its type), and holes in the numbering.
fn fix_types(f: &mut Function) {
    let _ = f;
}

fn body_line(f: &mut Function, p: &mut P, cur_block: &mut Option<usize>) -> Result<(), String> {
    // Header lines.
    if p.is_word("slot") {
        p.i += 1;
        let _ = match p.next()? {
            Tok::Slot(n) => n,
            t => return Err(format!("expected $slot, found {t:?}")),
        };
        let mut s = Slot { size: 0, align: 1, name: String::new(), param: None };
        while p.peek().is_some() {
            if let Some(Tok::Str(n)) = p.peek().cloned() {
                p.i += 1;
                s.name = n;
                continue;
            }
            match p.word()?.as_str() {
                "size" => s.size = p.num()? as u16,
                "align" => s.align = p.num()? as u16,
                "param" => s.param = Some(p.num()? as u32),
                o => return Err(format!("unknown slot attribute {o}")),
            }
        }
        f.slots.push(s);
        return Ok(());
    }
    if p.is_word("var") {
        p.i += 1;
        match p.next()? {
            Tok::Var(_) => {}
            t => return Err(format!("expected !var, found {t:?}")),
        }
        let name = p.string()?;
        let mut v = DbgVar { name, ty: 0, scope: 0, line: 0, param: None };
        while p.peek().is_some() {
            match p.word()?.as_str() {
                "type" => v.ty = p.num()? as u32,
                "scope" => v.scope = p.num()? as u32,
                "line" => v.line = p.num()? as u32,
                "param" => v.param = Some(p.num()? as u32),
                o => return Err(format!("unknown var attribute {o}")),
            }
        }
        f.vars.push(v);
        return Ok(());
    }
    if p.is_word("scope") {
        p.i += 1;
        let _ = p.num()?;
        if !p.eat_word("parent") {
            return Err("expected 'parent'".into());
        }
        let parent = p.num()? as u32;
        let mut inlined = None;
        if p.eat_word("inlined") {
            let name = p.string()?;
            let file = p.num()? as u32;
            let line = p.num()? as u32;
            let col = p.num()? as u32;
            inlined = Some((name, Loc::new(file, line, col)));
        }
        f.scopes.push(IrScope { parent: Some(parent), inlined });
        return Ok(());
    }
    // Block label.
    if let Some(Tok::Blk(n)) = p.peek().cloned()
        && p.t.last() == Some(&Tok::P(':'))
    {
        p.i += 1;
        while f.blocks.len() <= n as usize {
            f.add_block();
        }
        if p.eat('(') && !p.eat(')') {
            loop {
                let v = p.val()?;
                p.expect(':')?;
                let t = p.ty()?;
                ensure(f, v, t);
                f.blocks[n as usize].params.push(v);
                if p.eat(')') {
                    break;
                }
                p.expect(',')?;
            }
        }
        p.expect(':')?;
        p.end()?;
        *cur_block = Some(n as usize);
        return Ok(());
    }
    let b = cur_block.ok_or("instruction outside a block")?;
    // Terminators.
    if let Some(Tok::Word(w)) = p.peek().cloned() {
        let term = match w.as_str() {
            "br" => {
                p.i += 1;
                Some(Term::Br(p.target()?))
            }
            "condbr" => {
                p.i += 1;
                let c = p.val()?;
                p.expect(',')?;
                let a = p.target()?;
                p.expect(',')?;
                let e = p.target()?;
                Some(Term::CondBr(c, a, e))
            }
            "switch" => {
                p.i += 1;
                let v = p.val()?;
                p.expect(',')?;
                p.expect('[')?;
                let mut cases = Vec::new();
                if !p.eat(']') {
                    loop {
                        let c = p.num()?;
                        p.expect(':')?;
                        cases.push((c, p.target()?));
                        if p.eat(']') {
                            break;
                        }
                        p.expect(',')?;
                    }
                }
                p.expect(',')?;
                if !p.eat_word("default") {
                    return Err("expected 'default'".into());
                }
                Some(Term::Switch(v, cases, p.target()?))
            }
            "ret" => {
                p.i += 1;
                let v = if let Some(Tok::Val(n)) = p.peek().cloned() {
                    p.i += 1;
                    Some(Value(n))
                } else {
                    None
                };
                Some(Term::Ret(v))
            }
            "unreachable" => {
                p.i += 1;
                Some(Term::Unreachable)
            }
            _ => None,
        };
        if let Some(t) = term {
            let (loc, scope) = p.loc()?;
            p.end()?;
            let blk = &mut f.blocks[b];
            blk.term = t;
            blk.term_loc = loc;
            blk.term_scope = scope;
            return Ok(());
        }
    }
    // Instructions.
    let res = if let Some(Tok::Val(n)) = p.peek().cloned() {
        p.i += 1;
        p.expect('=')?;
        Some(Value(n))
    } else {
        None
    };
    let w = p.word()?;
    let mut rt: Option<Ty> = None;
    let op = match w.as_str() {
        "const" => {
            let t = p.ty()?;
            rt = Some(t);
            Op::Const(t.wrap(p.num()? as u64) as i64)
        }
        "addr" => {
            rt = Some(Ty::Ptr);
            let n = p.sym()?;
            let o = p.offset()?;
            Op::Addr(n, o)
        }
        "slotaddr" => {
            rt = Some(Ty::Ptr);
            match p.next()? {
                Tok::Slot(n) => Op::SlotAddr(SlotId(n)),
                t => return Err(format!("expected $slot, found {t:?}")),
            }
        }
        "neg" | "not" => {
            rt = Some(p.ty()?);
            Op::Un(if w == "neg" { UnOp::Neg } else { UnOp::Not }, p.val()?)
        }
        "cmp" => {
            rt = Some(Ty::I1);
            let o = p.word()?;
            let o = CmpOp::from_name(&o).ok_or_else(|| format!("unknown comparison {o}"))?;
            let a = p.val()?;
            p.expect(',')?;
            Op::Cmp(o, a, p.val()?)
        }
        "ptradd" => {
            rt = Some(Ty::Ptr);
            let a = p.val()?;
            p.expect(',')?;
            Op::PtrAdd(a, p.val()?)
        }
        "select" => {
            rt = Some(p.ty()?);
            let c = p.val()?;
            p.expect(',')?;
            let a = p.val()?;
            p.expect(',')?;
            Op::Select(c, a, p.val()?)
        }
        "load" => {
            rt = Some(p.ty()?);
            let a = p.val()?;
            Op::Load(a, p.eat_word("volatile"))
        }
        "store" => {
            let a = p.val()?;
            p.expect(',')?;
            let v = p.val()?;
            Op::Store(a, v, p.eat_word("volatile"))
        }
        "call" => {
            if let Some(Tok::Word(_)) = p.peek() {
                rt = Some(p.ty()?);
            }
            let callee = if p.eat('*') { Callee::Indirect(p.val()?) } else { Callee::Direct(p.sym()?) };
            Op::Call(callee, p.vals()?)
        }
        "intr" => {
            let mut k = p.word()?;
            if let Some(t) = Ty::from_name(&k) {
                rt = Some(t);
                k = p.word()?;
            }
            let i = Intr::from_name(&k).ok_or_else(|| format!("unknown intrinsic {k}"))?;
            Op::Intrinsic(i, p.vals()?)
        }
        "dbg.value" => {
            let v = match p.next()? {
                Tok::Var(n) => VarId(n),
                t => return Err(format!("expected !var, found {t:?}")),
            };
            p.expect(',')?;
            let d = match p.next()? {
                Tok::Val(n) => DbgVal::Value(Value(n)),
                Tok::Num(n) => DbgVal::Const(n),
                Tok::Word(w) if w == "undef" => DbgVal::Undef,
                t => return Err(format!("bad dbg.value operand {t:?}")),
            };
            Op::DbgValue(v, d)
        }
        "dbg.declare" => {
            let v = match p.next()? {
                Tok::Var(n) => VarId(n),
                t => return Err(format!("expected !var, found {t:?}")),
            };
            p.expect(',')?;
            match p.next()? {
                Tok::Slot(n) => Op::DbgDeclare(v, SlotId(n)),
                t => return Err(format!("expected $slot, found {t:?}")),
            }
        }
        "stmt" => Op::Stmt,
        "asm" => {
            if let Some(Tok::Word(_)) = p.peek() {
                rt = Some(p.ty()?);
            }
            Op::Asm(p.string()?)
        }
        other => {
            if let Some(o) = BinOp::from_name(other) {
                rt = Some(p.ty()?);
                let a = p.val()?;
                p.expect(',')?;
                Op::Bin(o, a, p.val()?)
            } else if let Some(c) = CastOp::from_name(other) {
                rt = Some(p.ty()?);
                Op::Cast(c, p.val()?)
            } else {
                return Err(format!("unknown instruction '{other}'"));
            }
        }
    };
    let (loc, scope) = p.loc()?;
    p.end()?;
    match (res, rt) {
        (Some(r), Some(t)) => ensure(f, r, t),
        (Some(_), None) => return Err("this instruction has no result".into()),
        (None, Some(_)) if !matches!(op, Op::Call(..) | Op::Intrinsic(..) | Op::Asm(_)) => {
            return Err("missing result value".into());
        }
        (None, Some(_)) => return Err("a call with a result type needs a result value".into()),
        _ => {}
    }
    f.blocks[b].insts.push(Inst { res, op, loc, scope });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"file 0 "main.c" c
type 0 {"kind":"int","name":"int","size":2,"signed":true}
global @count: size 2 align 1 sym "_count" dbg 0 @0:1:5 = zero
global @tab: size 5 align 1 sym "_tab" const = { bytes "010aff", addr @count+1 }
extern @beep(i16) sym "beep" contract "beep(HL=pitch:u16) clobbers all"
func @main(i16) -> i16 sym "_main" @0:3:1 {
  slot $0 size 2 align 1 "x"
  var !0 "x" type 0 scope 1 line 4
  scope 1 parent 0
b0(%0: i16):
  stmt @0:4:3 #1
  %1 = const i16 -5 @0:4:7
  %2 = slotaddr $0 @0:4:3
  store %2, %1 @0:4:3
  %3 = load i16 %2 volatile
  %4 = cmp slt %3, %0
  condbr %4, b1(%3), b2 @0:5:3
b1(%5: i16):
  %6 = call i16 @main(%5)
  call @beep(%6)
  dbg.value !0, %6
  dbg.value !0, 7
  dbg.declare !0, $0
  %7 = addr @tab+2
  %8 = intr i8 in(%6)
  %9 = sext i32 %8
  %10 = ptradd %7, %6
  switch %6, [1: b2, -2: b1(%6)], default b2
b2:
  ret %0
}
"#;

    #[test]
    fn round_trip() {
        let m = module(SAMPLE).unwrap();
        let text = crate::print::module(&m);
        let m2 = module(&text).unwrap();
        assert_eq!(m, m2);
        assert_eq!(crate::print::module(&m2), text);
        assert_eq!(m.globals[1].init.as_ref().unwrap()[0], Init::Bytes(vec![1, 10, 255]));
        let f = &m.functions[0];
        assert_eq!(f.ty(Value(4)), Ty::I1);
        assert_eq!(f.blocks[0].insts[1].op, Op::Const(0xFFFB));
    }

    #[test]
    fn errors_have_lines() {
        let e = module("func @f() {\nb0:\n  %0 = frob i16 %1\n}\n").unwrap_err();
        assert!(e.starts_with("line 3:"), "{e}");
        assert!(module("func @f() {\nb0:\n  ret\n").is_err());
    }
}
