//! The IR's text form (printing). [`crate::parse`] reads it back; a module
//! printed, parsed and printed again gives the same text.
//!
//! ```text
//! file 0 "main.c" c
//! type 0 {"kind":"int","name":"int","size":2,"signed":true}
//! global @count: size 2 align 1 sym "_count" dbg 0 @0:1:5 = zero
//! extern @beep(i16) sym "beep" contract "beep(HL=pitch:u16) clobbers all"
//! func @main() -> i16 sym "_main" @0:3:1 {
//!   slot $0 size 2 align 1 "x"
//!   var !0 "x" type 0 scope 0 line 4
//! b0:
//!   stmt @0:4:3
//!   %0 = const i16 5 @0:4:7
//!   %1 = slotaddr $0 @0:4:3
//!   store %1, %0 @0:4:3
//!   %2 = load i16 %1 @0:5:10
//!   ret %2 @0:5:3
//! }
//! ```
//!
//! A location is `@file:line:col` (omitted when line is 0), a scope other
//! than the function's own is `#n`.

use std::fmt::Write;

use crate::*;

fn loc_suffix(out: &mut String, loc: Loc, scope: u32) {
    if !loc.is_none() {
        let _ = write!(out, " @{}:{}:{}", loc.file, loc.line, loc.col);
    }
    if scope != 0 {
        let _ = write!(out, " #{scope}");
    }
}

pub fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for &c in s.as_bytes() {
        match c {
            b'"' => o.push_str("\\\""),
            b'\\' => o.push_str("\\\\"),
            0x20..=0x7E => o.push(c as char),
            c => {
                let _ = write!(o, "\\x{c:02x}");
            }
        }
    }
    o.push('"');
    o
}

fn signed_const(t: Ty, c: i64) -> i64 {
    if t.is_int() || t == Ty::Ptr { t.signed(c as u64) } else { c }
}

fn target(t: &Target) -> String {
    let args: Vec<String> = t.args.iter().map(|a| format!("%{}", a.0)).collect();
    format!("b{}({})", t.block.0, args.join(", "))
}

fn vals(v: &[Value]) -> String {
    v.iter().map(|a| format!("%{}", a.0)).collect::<Vec<_>>().join(", ")
}

/// One instruction without its location.
pub fn inst_text(f: &Function, i: &Inst) -> String {
    let mut s = String::new();
    if let Some(r) = i.res {
        let _ = write!(s, "%{} = ", r.0);
    }
    let rt = i.res.map(|r| f.ty(r));
    let rts = rt.map_or("", |t| t.name());
    match &i.op {
        Op::Const(c) => {
            let _ = write!(s, "const {rts} {}", signed_const(rt.unwrap_or(Ty::I16), *c));
        }
        Op::Addr(n, off) => {
            let _ = write!(s, "addr @{n}");
            if *off != 0 {
                let _ = write!(s, "{off:+}");
            }
        }
        Op::SlotAddr(sl) => {
            let _ = write!(s, "slotaddr ${}", sl.0);
        }
        Op::Bin(op, a, b) => {
            let _ = write!(s, "{} {rts} %{}, %{}", op.name(), a.0, b.0);
        }
        Op::Un(op, a) => {
            let n = match op {
                UnOp::Neg => "neg",
                UnOp::Not => "not",
            };
            let _ = write!(s, "{n} {rts} %{}", a.0);
        }
        Op::Cmp(op, a, b) => {
            let _ = write!(s, "cmp {} %{}, %{}", op.name(), a.0, b.0);
        }
        Op::Cast(op, a) => {
            let _ = write!(s, "{} {rts} %{}", op.name(), a.0);
        }
        Op::PtrAdd(p, n) => {
            let _ = write!(s, "ptradd %{}, %{}", p.0, n.0);
        }
        Op::Select(c, a, b) => {
            let _ = write!(s, "select {rts} %{}, %{}, %{}", c.0, a.0, b.0);
        }
        Op::Load(p, v) => {
            let _ = write!(s, "load {rts} %{}{}", p.0, if *v { " volatile" } else { "" });
        }
        Op::Store(p, v, vol) => {
            let _ = write!(s, "store %{}, %{}{}", p.0, v.0, if *vol { " volatile" } else { "" });
        }
        Op::Call(c, args) => {
            s.push_str("call ");
            if let Some(t) = rt {
                let _ = write!(s, "{t} ");
            }
            match c {
                Callee::Direct(n) => {
                    let _ = write!(s, "@{n}");
                }
                Callee::Indirect(p) => {
                    let _ = write!(s, "*%{}", p.0);
                }
            }
            let _ = write!(s, "({})", vals(args));
        }
        Op::Intrinsic(k, args) => {
            s.push_str("intr ");
            if let Some(t) = rt {
                let _ = write!(s, "{t} ");
            }
            let _ = write!(s, "{}({})", k.name(), vals(args));
        }
        Op::DbgValue(v, d) => {
            let _ = match d {
                DbgVal::Value(x) => write!(s, "dbg.value !{}, %{}", v.0, x.0),
                DbgVal::Const(c) => write!(s, "dbg.value !{}, {c}", v.0),
                DbgVal::Undef => write!(s, "dbg.value !{}, undef", v.0),
            };
        }
        Op::DbgDeclare(v, sl) => {
            let _ = write!(s, "dbg.declare !{}, ${}", v.0, sl.0);
        }
        Op::Stmt => s.push_str("stmt"),
        Op::Asm(text) => {
            s.push_str("asm ");
            if let Some(t) = rt {
                let _ = write!(s, "{t} ");
            }
            s.push_str(&quote(text));
        }
    }
    s
}

pub fn term_text(t: &Term) -> String {
    match t {
        Term::Br(t) => format!("br {}", target(t)),
        Term::CondBr(c, a, b) => format!("condbr %{}, {}, {}", c.0, target(a), target(b)),
        Term::Switch(v, cases, d) => {
            let cs: Vec<String> = cases.iter().map(|(c, t)| format!("{c}: {}", target(t))).collect();
            format!("switch %{}, [{}], default {}", v.0, cs.join(", "), target(d))
        }
        Term::Ret(Some(v)) => format!("ret %{}", v.0),
        Term::Ret(None) => "ret".into(),
        Term::Unreachable => "unreachable".into(),
    }
}

fn sig_text(params: &[Ty], ret: Option<Ty>) -> String {
    let p: Vec<&str> = params.iter().map(|t| t.name()).collect();
    match ret {
        Some(r) => format!("({}) -> {r}", p.join(", ")),
        None => format!("({})", p.join(", ")),
    }
}

pub fn function(f: &Function) -> String {
    let mut s = String::new();
    let _ = write!(s, "func @{}{} sym {}", f.name, sig_text(&f.params, f.ret), quote(&f.symbol));
    if f.attrs.internal {
        s.push_str(" internal");
    }
    if f.attrs.ret_bool {
        s.push_str(" bool");
    }
    if f.attrs.interrupt {
        s.push_str(" interrupt");
    }
    if f.attrs.cold {
        s.push_str(" cold");
    }
    if f.attrs.noinline {
        s.push_str(" noinline");
    }
    if !f.attrs.section.is_empty() {
        let _ = write!(s, " section {}", quote(&f.attrs.section));
    }
    if f.attrs.conv != CallConv::Default {
        let _ = write!(s, " {}", f.attrs.conv.name());
    }
    if f.attrs.asm_pops {
        s.push_str(" asm_pops");
    }
    if let Some(t) = f.dbg_ty {
        let _ = write!(s, " dbgty {t}");
    }
    loc_suffix(&mut s, f.loc, 0);
    s.push_str(" {\n");
    for (i, sl) in f.slots.iter().enumerate() {
        let _ = write!(s, "  slot ${i} size {} align {} {}", sl.size, sl.align, quote(&sl.name));
        if let Some(k) = sl.param {
            let _ = write!(s, " param {k}");
        }
        s.push('\n');
    }
    for (i, v) in f.vars.iter().enumerate() {
        let _ = write!(s, "  var !{i} {} type {} scope {} line {}", quote(&v.name), v.ty, v.scope, v.line);
        if let Some(p) = v.param {
            let _ = write!(s, " param {p}");
        }
        s.push('\n');
    }
    for (i, sc) in f.scopes.iter().enumerate().skip(1) {
        let _ = write!(s, "  scope {i} parent {}", sc.parent.unwrap_or(0));
        if let Some((name, l)) = &sc.inlined {
            let _ = write!(s, " inlined {} {} {} {}", quote(name), l.file, l.line, l.col);
        }
        s.push('\n');
    }
    for (bi, b) in f.blocks.iter().enumerate() {
        let _ = write!(s, "b{bi}");
        if !b.params.is_empty() {
            let ps: Vec<String> = b.params.iter().map(|p| format!("%{}: {}", p.0, f.ty(*p))).collect();
            let _ = write!(s, "({})", ps.join(", "));
        }
        s.push_str(":\n");
        for i in &b.insts {
            s.push_str("  ");
            s.push_str(&inst_text(f, i));
            loc_suffix(&mut s, i.loc, i.scope);
            s.push('\n');
        }
        s.push_str("  ");
        s.push_str(&term_text(&b.term));
        loc_suffix(&mut s, b.term_loc, b.term_scope);
        s.push('\n');
    }
    s.push_str("}\n");
    s
}

pub fn module(m: &Module) -> String {
    let mut s = String::new();
    for (i, f) in m.files.iter().enumerate() {
        let _ = writeln!(s, "file {i} {} {}", quote(&f.path), f.lang.id());
    }
    for (i, t) in m.types.iter().enumerate() {
        let _ = writeln!(s, "type {i} {}", zxc_debug::type_json(t).to_compact());
    }
    for g in &m.globals {
        let _ = write!(s, "global @{}: size {} align {} sym {}", g.name, g.size, g.align, quote(&g.symbol));
        for (flag, name) in [(g.konst, "const"), (g.volatile, "volatile"), (g.internal, "internal"), (g.external, "external")] {
            if flag {
                let _ = write!(s, " {name}");
            }
        }
        if let Some((t, l)) = g.dbg {
            let _ = write!(s, " dbg {t}");
            loc_suffix(&mut s, l, 0);
        }
        match &g.init {
            None => s.push_str(" = zero"),
            Some(items) => {
                let parts: Vec<String> = items
                    .iter()
                    .map(|it| match it {
                        Init::Bytes(b) => {
                            format!("bytes \"{}\"", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
                        }
                        Init::Addr(n, o) => {
                            if *o != 0 {
                                format!("addr @{n}{o:+}")
                            } else {
                                format!("addr @{n}")
                            }
                        }
                        Init::Zero(n) => format!("zero {n}"),
                    })
                    .collect();
                let _ = write!(s, " = {{ {} }}", parts.join(", "));
            }
        }
        s.push('\n');
    }
    for e in &m.externs {
        let _ = write!(s, "extern @{}{} sym {}", e.name, sig_text(&e.params, e.ret), quote(&e.symbol));
        if e.ret_bool {
            s.push_str(" bool");
        }
        if let Some(c) = &e.contract {
            let _ = write!(s, " contract {}", quote(c));
        }
        s.push('\n');
    }
    for f in &m.functions {
        s.push_str(&function(f));
    }
    s
}
