//! Lowering of the typed AST of every translation unit into one zxc-ir
//! module: name resolution across units (statics renamed on collision),
//! globals with little-endian initialisers, functions with locals in
//! slots, debug types, scopes and statement markers.

use std::collections::{HashMap, HashSet};

use zxc_debug::{Dim, Field};
use zxc_ir::{
    BinOp, BlockId, Builder, Callee, CmpOp, DbgType, DbgVar, Extern, Function, Global, Init, Intr, Lang, Loc, Module, SlotId,
    Ty, TypeId, UnOp, Value, VarId,
};

use crate::Diagnostic;
use crate::ast::*;
use crate::parse::{AddrBase, CVal, const_eval};
use crate::pp::Pos;
use crate::types::*;

/// One parsed translation unit and the files its preprocessor read.
pub struct Unit {
    pub tu: Tu,
    pub files: Vec<(String, String)>,
}

/// IR name and symbol of a file-scope entity.
#[derive(Clone, Debug)]
struct Name {
    ir: String,
    sym: String,
}

type Sig = (Vec<Ty>, Option<Ty>);

fn diag(files: &[(String, String)], p: Pos, error: bool, m: impl Into<String>) -> Diagnostic {
    let file = files.get(p.file as usize).map_or("?".to_string(), |f| f.0.clone());
    Diagnostic { file, line: p.line, col: p.col, error, message: m.into() }
}

/// IR type of a parameter or return value; structs travel as pointers.
fn abi_ty(t: &CType) -> Option<Ty> {
    if t.is_struct() { Some(Ty::Ptr) } else { t.ir() }
}

/// The IR signature of a C function type (a struct return becomes a
/// hidden first pointer argument).
pub fn fn_sig(ft: &FnType) -> Sig {
    let mut params = Vec::new();
    let ret = if ft.ret.is_struct() {
        params.push(Ty::Ptr);
        None
    } else {
        ft.ret.ir()
    };
    params.extend(ft.params.iter().filter_map(abi_ty));
    if ft.variadic {
        // The address of the variadic arguments (see `FL::call`).
        params.push(Ty::Ptr);
    }
    (params, ret)
}

fn is_signed(t: &CType) -> bool {
    t.is_integer() && !t.is_unsigned()
}

fn deep_qual(t: &CType) -> (bool, bool) {
    match &t.k {
        K::Array(e, _) => {
            let (k, v) = deep_qual(e);
            (k || t.konst, v || t.vol)
        }
        _ => (t.konst, t.vol),
    }
}

/// Lower a whole program.
pub fn program(units: &[Unit]) -> Result<(Module, Vec<Diagnostic>), Vec<Diagnostic>> {
    let mut m = Module::default();
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let fmaps: Vec<Vec<u32>> = units.iter().map(|u| u.files.iter().map(|f| m.add_file(&f.0, Lang::C)).collect()).collect();

    // ---------------------------------------------------------------- names
    // File-scope names per unit and whether they are internal.
    let mut internal: Vec<HashSet<String>> = Vec::new();
    let mut usage: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, u) in units.iter().enumerate() {
        let mut int = HashSet::new();
        let mut all = HashSet::new();
        for f in &u.tu.funcs {
            all.insert(f.name.clone());
            if f.internal {
                int.insert(f.name.clone());
            }
        }
        for d in &u.tu.fdecls {
            all.insert(d.name.clone());
            if d.internal {
                int.insert(d.name.clone());
            }
        }
        for g in &u.tu.globals {
            all.insert(g.name.clone());
            if g.internal {
                int.insert(g.name.clone());
            }
        }
        for n in all {
            usage.entry(n).or_default().push(i);
        }
        internal.push(int);
    }
    let mut names: Vec<HashMap<String, Name>> = Vec::new();
    for (i, int) in internal.iter().enumerate() {
        let mut map = HashMap::new();
        for n in int {
            let collides = usage.get(n).is_some_and(|v| v.iter().any(|&t| t != i));
            let name = if n.contains('.') {
                Name {
                    ir: if collides { format!("{n}.{}", i + 1) } else { n.clone() },
                    sym: format!("__s{}_{}", i + 1, n.replace('.', "__")),
                }
            } else if collides {
                Name { ir: format!("{n}.{}", i + 1), sym: format!("__s{}_{n}", i + 1) }
            } else {
                Name { ir: n.clone(), sym: format!("_{n}") }
            };
            map.insert(n.clone(), name);
        }
        names.push(map);
    }
    let name_of = |i: usize, n: &str| -> Name {
        names[i].get(n).cloned().unwrap_or_else(|| Name { ir: n.to_string(), sym: format!("_{n}") })
    };

    // ---------------------------------------------------------------- functions and signatures
    let mut sigs: HashMap<String, Sig> = HashMap::new();
    let mut defined: HashMap<String, (usize, Pos)> = HashMap::new();
    for (i, u) in units.iter().enumerate() {
        for f in &u.tu.funcs {
            let n = name_of(i, &f.name);
            if let Some((j, _)) = defined.get(&n.ir) {
                let first = &units[*j].files;
                let _ = first;
                errors.push(diag(&u.files, f.pos, true, format!("multiple definition of '{}'", f.name)));
                continue;
            }
            defined.insert(n.ir.clone(), (i, f.pos));
            sigs.insert(n.ir.clone(), fn_sig(&f.ty));
        }
    }
    // Declared but not defined: externs (first prototype wins, contracts merged).
    let mut externs: Vec<Extern> = Vec::new();
    let mut ext_index: HashMap<String, usize> = HashMap::new();
    let mut ext_proto: HashMap<String, bool> = HashMap::new();
    for (i, u) in units.iter().enumerate() {
        for d in &u.tu.fdecls {
            let n = name_of(i, &d.name);
            if defined.contains_key(&n.ir) {
                if d.contract.is_some() {
                    warnings.push(diag(&u.files, d.pos, false, format!("__contract ignored: '{}' is defined in C", d.name)));
                }
                continue;
            }
            let (params, ret) = fn_sig(&d.ty);
            let symbol = match &d.contract {
                Some(c) => c.split('(').next().unwrap_or("").trim().to_string(),
                None => n.sym.clone(),
            };
            if d.contract.as_ref().is_some_and(|_| symbol.is_empty() || !symbol.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
                errors.push(diag(&u.files, d.pos, true, "__contract must start with the routine's name, as in \"name(...)\""));
            }
            if d.internal && !d.contract.is_some() {
                warnings.push(diag(&u.files, d.pos, false, format!("'{}' declared 'static' but never defined", d.name)));
            }
            match ext_index.get(&n.ir) {
                Some(&k) => {
                    let e = &mut externs[k];
                    if d.ty.proto && !ext_proto[&n.ir] {
                        e.params = params;
                        e.ret = ret;
                        ext_proto.insert(n.ir.clone(), true);
                    } else if d.ty.proto && (e.params != params || e.ret != ret) {
                        errors.push(diag(&u.files, d.pos, true, format!("conflicting types for '{}'", d.name)));
                    }
                    match (&e.contract, &d.contract) {
                        (None, Some(c)) => {
                            e.contract = Some(c.clone());
                            e.symbol = symbol;
                        }
                        (Some(a), Some(b)) if a != b => {
                            errors.push(diag(&u.files, d.pos, true, format!("conflicting __contract for '{}'", d.name)));
                        }
                        _ => {}
                    }
                }
                None => {
                    ext_index.insert(n.ir.clone(), externs.len());
                    ext_proto.insert(n.ir.clone(), d.ty.proto);
                    externs.push(Extern {
                        name: n.ir.clone(),
                        symbol,
                        params,
                        ret,
                        contract: d.contract.clone(),
                        ret_bool: d.ty.ret.is_bool(),
                    });
                }
            }
        }
    }
    for e in &externs {
        sigs.insert(e.name.clone(), (e.params.clone(), e.ret));
    }

    // ---------------------------------------------------------------- global variables
    // External variables: who owns the storage.
    let mut owner: HashMap<String, (usize, usize)> = HashMap::new();
    let mut ext_only: Vec<(usize, usize)> = Vec::new();
    {
        let mut seen: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        let mut order = Vec::new();
        for (i, u) in units.iter().enumerate() {
            for (k, g) in u.tu.globals.iter().enumerate() {
                if g.internal {
                    continue;
                }
                if defined.contains_key(&g.name) || ext_index.contains_key(&g.name) {
                    errors.push(diag(&u.files, g.pos, true, format!("'{}' is both a function and a variable", g.name)));
                    continue;
                }
                let e = seen.entry(g.name.clone()).or_default();
                if e.is_empty() {
                    order.push(g.name.clone());
                }
                e.push((i, k));
            }
        }
        for n in order {
            let v = &seen[&n];
            let defs: Vec<_> = v.iter().filter(|(i, k)| units[*i].tu.globals[*k].kind == GKind::Defined).collect();
            if defs.len() > 1 {
                let (i, k) = *defs[1];
                errors.push(diag(&units[i].files, units[i].tu.globals[k].pos, true, format!("multiple definition of '{n}'")));
            }
            let pick = defs.first().copied().copied().or_else(|| {
                // The tentative definition with the largest size.
                v.iter()
                    .filter(|(i, k)| units[*i].tu.globals[*k].kind == GKind::Tentative)
                    .max_by_key(|(i, k)| size_of(&units[*i].tu.globals[*k].ty, &units[*i].tu.structs))
                    .copied()
            });
            match pick {
                Some(p) => {
                    owner.insert(n, p);
                }
                None => ext_only.push(v[0]),
            }
        }
    }

    // ---------------------------------------------------------------- per unit
    for (i, u) in units.iter().enumerate() {
        let mut cx = Cx {
            m: &mut m,
            tu: &u.tu,
            ti: i,
            fmap: &fmaps[i],
            files: &u.files,
            names: &names[i],
            sigs: &sigs,
            errors: Vec::new(),
            warnings: Vec::new(),
            tcache: HashMap::new(),
            ntemplates: 0,
        };
        // String literals.
        for (k, s) in u.tu.strings.iter().enumerate() {
            let ch = CType::new(K::Int { kind: IntKind::Char, unsigned: true, plain: true });
            let t = cx.dbg_type(&CType::array(ch, Some(s.len() as u32)));
            cx.m.globals.push(Global {
                name: cx.strname(k as u32),
                symbol: format!("__str{}_{k}", i + 1),
                size: s.len() as u16,
                align: 1,
                init: Some(vec![Init::Bytes(s.clone())]),
                konst: true,
                volatile: false,
                internal: true,
                dbg: Some((t, Loc::NONE)),
                external: false,
            });
        }
        // Objects.
        for (k, g) in u.tu.globals.iter().enumerate() {
            if !g.internal && owner.get(&g.name) != Some(&(i, k)) {
                continue;
            }
            cx.global(g);
        }
        // Functions.
        for f in &u.tu.funcs {
            if defined.get(&cx.irname(&f.name)).is_some_and(|d| d.0 != i) {
                continue;
            }
            let func = lower_function(&mut cx, f);
            cx.m.functions.push(func);
        }
        errors.append(&mut cx.errors);
        warnings.append(&mut cx.warnings);
    }
    // Undefined extern variables.
    for (i, k) in ext_only {
        let u = &units[i];
        let g = &u.tu.globals[k];
        let mut cx = Cx {
            m: &mut m,
            tu: &u.tu,
            ti: i,
            fmap: &fmaps[i],
            files: &u.files,
            names: &names[i],
            sigs: &sigs,
            errors: Vec::new(),
            warnings: Vec::new(),
            tcache: HashMap::new(),
            ntemplates: 0,
        };
        let t = cx.dbg_type(&g.ty);
        let loc = cx.loc(g.pos);
        let (konst, volatile) = deep_qual(&g.ty);
        let size = size_of(&g.ty, &u.tu.structs);
        m.globals.push(Global {
            name: g.name.clone(),
            symbol: format!("_{}", g.name),
            size: size.min(0xFFFF) as u16,
            align: 1,
            init: None,
            konst,
            volatile,
            internal: false,
            dbg: Some((t, loc)),
            external: true,
        });
    }
    m.externs = externs;
    if errors.is_empty() { Ok((m, warnings)) } else { Err(errors) }
}

/// Per-unit lowering context.
struct Cx<'a> {
    m: &'a mut Module,
    tu: &'a Tu,
    ti: usize,
    fmap: &'a [u32],
    files: &'a [(String, String)],
    names: &'a HashMap<String, Name>,
    sigs: &'a HashMap<String, Sig>,
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
    /// Struct id -> debug type.
    tcache: HashMap<u32, TypeId>,
    ntemplates: u32,
}

impl Cx<'_> {
    fn loc(&self, p: Pos) -> Loc {
        match self.fmap.get(p.file as usize) {
            Some(&f) => Loc::new(f, p.line, p.col),
            None => Loc::NONE,
        }
    }
    fn err(&mut self, p: Pos, m: impl Into<String>) {
        let d = diag(self.files, p, true, m);
        self.errors.push(d);
    }
    fn size(&self, t: &CType) -> u32 {
        size_of(t, &self.tu.structs)
    }
    fn irname(&self, n: &str) -> String {
        self.names.get(n).map_or_else(|| n.to_string(), |x| x.ir.clone())
    }
    fn symbol(&self, n: &str) -> String {
        self.names.get(n).map_or_else(|| format!("_{n}"), |x| x.sym.clone())
    }
    fn strname(&self, k: u32) -> String {
        format!("str.{}.{k}", self.ti)
    }

    fn dbg_type(&mut self, t: &CType) -> TypeId {
        if let Some(n) = &t.tdname {
            let inner = CType { tdname: None, ..t.clone() };
            let id = self.dbg_type(&inner);
            return self.m.add_type(DbgType::Typedef { name: n.to_string(), ty: id });
        }
        let ty = match &t.k {
            K::Void => DbgType::Void,
            K::Int { kind: IntKind::Bool, .. } => DbgType::Bool,
            K::Int { kind: IntKind::Char, unsigned, .. } => DbgType::Char { signed: !unsigned },
            K::Int { kind, unsigned, .. } => {
                let base = match kind {
                    IntKind::Short => "short",
                    IntKind::Long => "long",
                    _ => "int",
                };
                let name = if *unsigned { format!("unsigned {base}") } else { base.to_string() };
                DbgType::Int { name, size: (int_bits(*kind) / 8) as u8, signed: !unsigned }
            }
            K::Enum(i) => {
                let e = &self.tu.enums[*i as usize];
                DbgType::Enum { name: e.name.clone(), size: 2, values: e.values.clone() }
            }
            K::Ptr(b) => {
                if b.is_void() && b.tdname.is_none() {
                    DbgType::Pointer { to: None }
                } else {
                    let to = self.dbg_type(b);
                    DbgType::Pointer { to: Some(to) }
                }
            }
            K::Array(el, n) => {
                let inner = self.dbg_type(el);
                let dim = Dim { lo: 0, count: n.unwrap_or(0) };
                match (&self.m.types[inner as usize], el.tdname.is_none()) {
                    (DbgType::Array { elem, dims }, true) => {
                        let mut d = vec![dim];
                        d.extend(dims.iter().copied());
                        DbgType::Array { elem: *elem, dims: d }
                    }
                    _ => DbgType::Array { elem: inner, dims: vec![dim] },
                }
            }
            K::Func(f) => {
                let ret = if f.ret.is_void() { None } else { Some(self.dbg_type(&f.ret)) };
                let params = f.params.iter().map(|p| self.dbg_type(p)).collect();
                DbgType::Function { ret, params }
            }
            K::Struct(i) => {
                if let Some(&id) = self.tcache.get(i) {
                    return id;
                }
                let d = &self.tu.structs[*i as usize];
                let (name, size, union) = (d.name.clone(), d.size, d.union);
                // Reserve the id first: members may point back to it.
                self.m.types.push(DbgType::Struct { name: name.clone(), size, fields: Vec::new(), union });
                let id = (self.m.types.len() - 1) as TypeId;
                self.tcache.insert(*i, id);
                let members = self.tu.structs[*i as usize].members.clone();
                let fields = members
                    .iter()
                    .filter(|m| !m.name.is_empty())
                    .map(|m| {
                        let mut ty = self.dbg_type(&m.ty);
                        if let Some(b) = m.bf {
                            ty = self.m.add_type(DbgType::BitField { ty, bit: b.bit, bits: b.width });
                        }
                        Field { name: m.name.clone(), ty, offset: m.offset }
                    })
                    .collect();
                self.m.types[id as usize] = DbgType::Struct { name, size, fields, union };
                return id;
            }
        };
        self.m.add_type(ty)
    }

    /// Initial bytes of an object from flattened initialiser entries.
    fn init_bytes(&mut self, size: u32, entries: &[InitEntry]) -> Option<Vec<Init>> {
        let mut bytes = vec![0u8; size as usize];
        let mut addrs: Vec<(u32, String, i32)> = Vec::new();
        let mut ok = true;
        for x in entries {
            let (off, ty, e) = (&x.off, &x.ty, &x.e);
            let sz = x.bytes(&|t| self.size(t));
            if off + sz > size {
                continue;
            }
            match const_eval(e, &self.tu.structs) {
                Some(CVal::Int(v)) if x.bf.is_some() => {
                    // The field's bits of the unit.
                    let b = x.bf.unwrap();
                    addrs.retain(|a| a.0 + 2 <= *off || a.0 >= off + sz);
                    let m = b.mask() << b.bit;
                    let mut unit = (0..sz).fold(0u64, |acc, k| acc | (bytes[(off + k) as usize] as u64) << (8 * k));
                    unit = (unit & !m) | ((v as u64) << b.bit & m);
                    for k in 0..sz {
                        bytes[(off + k) as usize] = (unit >> (8 * k)) as u8;
                    }
                }
                Some(CVal::Int(v)) if ty.is_scalar() => {
                    addrs.retain(|a| a.0 + 2 <= *off || a.0 >= off + sz);
                    for k in 0..sz {
                        bytes[(off + k) as usize] = (v >> (8 * k)) as u8;
                    }
                }
                Some(CVal::Addr(base, o)) if sz == 2 && ty.is_scalar() && x.bf.is_none() => {
                    let name = match base {
                        AddrBase::Global(n) | AddrBase::Func(n) => self.irname(&n),
                        AddrBase::Str(k) => self.strname(k),
                    };
                    addrs.retain(|a| a.0 + 2 <= *off || a.0 >= off + sz);
                    addrs.push((*off, name, o as i32));
                }
                _ => {
                    self.err(e.pos, "initialiser element is not a constant expression");
                    ok = false;
                }
            }
        }
        if !ok {
            return None;
        }
        addrs.sort_by_key(|a| a.0);
        let mut out = Vec::new();
        let mut pos = 0u32;
        let push_bytes = |out: &mut Vec<Init>, b: &[u8]| {
            if b.is_empty() {
                return;
            }
            if b.len() >= 8 && b.iter().all(|&x| x == 0) {
                out.push(Init::Zero(b.len() as u16));
            } else {
                out.push(Init::Bytes(b.to_vec()));
            }
        };
        for (off, name, o) in addrs {
            push_bytes(&mut out, &bytes[pos as usize..off as usize]);
            out.push(Init::Addr(name, o));
            pos = off + 2;
        }
        push_bytes(&mut out, &bytes[pos as usize..]);
        Some(out)
    }

    fn global(&mut self, g: &GVar) {
        let mut ty = g.ty.clone();
        if let K::Array(e, None) = &ty.k {
            // `int a[];` with no size anywhere: one element.
            self.warnings.push(diag(self.files, g.pos, false, format!("array '{}' assumed to have one element", g.name)));
            ty = CType::array((**e).clone(), Some(1));
        }
        let size = self.size(&ty);
        if size > 0xFFFF {
            self.err(g.pos, format!("'{}' is too large ({size} bytes)", g.name));
            return;
        }
        let (konst, volatile) = deep_qual(&ty);
        let init = match &g.init {
            Some(entries) => match self.init_bytes(size, entries) {
                Some(v) => {
                    let all_zero = v.iter().all(|i| match i {
                        Init::Zero(_) => true,
                        Init::Bytes(b) => b.iter().all(|&x| x == 0),
                        Init::Addr(..) => false,
                    });
                    if all_zero && !konst { None } else { Some(v) }
                }
                None => return,
            },
            None if konst => Some(vec![Init::Zero(size as u16)]),
            None => None,
        };
        let t = self.dbg_type(&g.ty);
        let loc = self.loc(g.pos);
        let init = init.map(|v| if size == 0 { Vec::new() } else { v });
        if let Some(&b) = self.tu.bank.get(&g.name) {
            let n = self.irname(&g.name);
            self.m.data_banks.push((n, b));
        }
        self.m.globals.push(Global {
            name: self.irname(&g.name),
            symbol: self.symbol(&g.name),
            size: size as u16,
            align: 1,
            init,
            konst,
            volatile,
            internal: g.internal,
            dbg: Some((t, loc)),
            external: false,
        });
    }
}

// ==================================================================== functions

struct SwitchCx {
    ty: CType,
    cases: Vec<(i64, BlockId)>,
    default: Option<BlockId>,
}

struct FL<'c, 'a, 'f> {
    cx: &'c mut Cx<'a>,
    b: Builder<'f>,
    fd: &'a FuncDef,
    slots: Vec<SlotId>,
    vars: Vec<VarId>,
    scope_map: Vec<u32>,
    sret: Option<Value>,
    breaks: Vec<BlockId>,
    conts: Vec<BlockId>,
    switches: Vec<SwitchCx>,
    /// Label -> (block, defined).
    labels: HashMap<String, (BlockId, bool, Pos)>,
}

fn lower_function<'a>(cx: &mut Cx<'a>, fd: &'a FuncDef) -> Function {
    let (params, ret) = fn_sig(&fd.ty);
    let name = cx.irname(&fd.name);
    let mut f = Function::new(&name, &params, ret);
    f.symbol = cx.symbol(&fd.name);
    f.attrs.internal = fd.internal;
    f.attrs.ret_bool = fd.ty.ret.is_bool();
    if let Some(b) = cx.tu.bank.get(&fd.name) {
        f.attrs.section = format!("bank{b}");
    }
    f.attrs.noinline = cx.tu.noinline.contains(&fd.name);
    f.attrs.used = cx.tu.used.contains(&fd.name);
    f.attrs.cold = cx.tu.cold.contains(&fd.name);
    f.loc = cx.loc(fd.pos);
    let fnty = CType::new(K::Func(fd.ty.clone()));
    f.dbg_ty = Some(cx.dbg_type(&fnty));
    // Scopes.
    let mut scope_map = vec![0u32];
    for i in 1..fd.scopes.len() {
        let parent = scope_map[fd.scopes[i] as usize];
        scope_map.push(f.add_scope(parent));
    }
    // Slots and variables.
    let mut slots = Vec::new();
    let mut vars = Vec::new();
    for l in &fd.locals {
        let size = cx.size(&l.ty).clamp(1, 0xFFFF);
        slots.push(f.add_slot(size as u16, 1, &l.name));
        let ty = cx.dbg_type(&l.ty);
        vars.push(f.add_var(DbgVar { name: l.name.clone(), ty, scope: scope_map[l.scope as usize], line: l.pos.line, param: l.param }));
    }
    {
        let b = Builder::new(&mut f);
        let mut fl = FL {
            cx,
            b,
            fd,
            slots,
            vars,
            scope_map,
            sret: None,
            breaks: Vec::new(),
            conts: Vec::new(),
            switches: Vec::new(),
            labels: HashMap::new(),
        };
        fl.body();
    }
    f
}

impl FL<'_, '_, '_> {
    fn at(&mut self, p: Pos) {
        self.b.loc = self.cx.loc(p);
    }
    fn err(&mut self, p: Pos, m: impl Into<String>) {
        self.cx.err(p, m);
    }
    fn new_block(&mut self) -> BlockId {
        self.b.new_block(&[])
    }
    fn i16c(&mut self, v: i64) -> Value {
        self.b.iconst(Ty::I16, v)
    }

    /// A global's address plus `off`: a constant for an `__at` variable.
    fn gaddr(&mut self, n: &str, off: i32) -> Value {
        if let Some(&a) = self.cx.tu.at.get(n) {
            return self.b.iconst(Ty::Ptr, (a as i64 + off as i64) & 0xFFFF);
        }
        let name = self.cx.irname(n);
        self.b.addr(&name, off)
    }

    fn body(&mut self) {
        let fd = self.fd;
        let entry = self.b.params(BlockId(0));
        let mut k = 0;
        if fd.ty.ret.is_struct() {
            self.sret = Some(entry[0]);
            k = 1;
        }
        for (i, &li) in fd.params.iter().enumerate() {
            let Some(&v) = entry.get(k + i) else { break };
            let l = &fd.locals[li as usize];
            self.at(l.pos);
            let (slot, var) = (self.slots[li as usize], self.vars[li as usize]);
            let p = self.b.slot_addr(slot);
            self.b.dbg_declare(var, slot);
            if l.ty.is_struct() {
                let n = self.i16c(self.cx.size(&l.ty) as i64);
                self.b.intrinsic(Intr::MemCpy, vec![p, v, n]);
            } else {
                self.b.store(p, v, l.ty.vol);
            }
        }
        // The body block shares scope 0 with the parameters.
        self.stmt(&fd.body);
        if !self.b.is_terminated() {
            self.at(fd.end);
            match self.b.f.ret {
                Some(t) => {
                    let z = self.b.iconst(t, 0);
                    self.b.ret(Some(z));
                }
                None => self.b.ret(None),
            }
        }
        let labels: Vec<_> = self.labels.iter().map(|(n, v)| (n.clone(), *v)).collect();
        for (n, (_, def, pos)) in labels {
            if !def {
                self.err(pos, format!("label '{n}' used but not defined"));
            }
        }
        // Every block ends with a terminator.
        for i in 0..self.b.f.blocks.len() {
            self.b.switch_to(BlockId(i as u32));
            if !self.b.is_terminated() {
                self.b.unreachable();
            }
        }
    }

    // ------------------------------------------------------------ statements

    fn live(&mut self) {
        if self.b.is_terminated() {
            let nb = self.new_block();
            self.b.switch_to(nb);
        }
    }

    fn marker(&mut self, p: Pos) {
        self.at(p);
        self.b.stmt();
    }

    fn label_block(&mut self, n: &str, pos: Pos) -> BlockId {
        if let Some(l) = self.labels.get(n) {
            return l.0;
        }
        let b = self.new_block();
        self.labels.insert(n.to_string(), (b, false, pos));
        b
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.k {
            SK::Empty => {}
            SK::Block(v, scope) => {
                let old = self.b.scope;
                self.b.scope = self.scope_map[*scope as usize];
                for x in v {
                    self.stmt(x);
                }
                self.b.scope = old;
            }
            SK::Label(n, inner) => {
                let blk = self.label_block(n, s.pos);
                let dup = self.labels.get_mut(n).is_some_and(|l| std::mem::replace(&mut l.1, true));
                if dup {
                    self.err(s.pos, format!("duplicate label '{n}'"));
                }
                self.at(s.pos);
                self.b.br(blk, vec![]);
                self.b.switch_to(blk);
                self.stmt(inner);
            }
            SK::Case(v, inner) => {
                let blk = self.new_block();
                self.at(s.pos);
                self.b.br(blk, vec![]);
                self.b.switch_to(blk);
                match self.switches.last_mut() {
                    Some(sw) => {
                        let v = wrap_int(&sw.ty, *v);
                        if sw.cases.iter().any(|c| c.0 == v) {
                            self.err(s.pos, format!("duplicate case value {v}"));
                        } else {
                            sw.cases.push((v, blk));
                        }
                    }
                    None => self.err(s.pos, "'case' outside a switch"),
                }
                self.stmt(inner);
            }
            SK::Default(inner) => {
                let blk = self.new_block();
                self.at(s.pos);
                self.b.br(blk, vec![]);
                self.b.switch_to(blk);
                match self.switches.last_mut() {
                    Some(sw) if sw.default.is_none() => sw.default = Some(blk),
                    Some(_) => self.err(s.pos, "multiple default labels in one switch"),
                    None => self.err(s.pos, "'default' outside a switch"),
                }
                self.stmt(inner);
            }
            _ => {
                self.live();
                self.simple(s);
            }
        }
    }

    fn simple(&mut self, s: &Stmt) {
        match &s.k {
            SK::Expr(e) => {
                self.marker(s.pos);
                self.effect(e);
            }
            SK::Decl(ds) => {
                // One marker per line of initialised declarators.
                let mut marked = 0;
                for (idx, init, pos) in ds {
                    let (slot, var) = (self.slots[*idx as usize], self.vars[*idx as usize]);
                    self.at(*pos);
                    self.b.dbg_declare(var, slot);
                    if let Some(entries) = init {
                        if pos.line != marked {
                            self.marker(*pos);
                            marked = pos.line;
                        }
                        self.init_local(*idx, entries, *pos);
                    }
                }
            }
            SK::If(c, a, b) => {
                self.marker(s.pos);
                let tb = self.new_block();
                let end = self.new_block();
                let fb = if b.is_some() { self.new_block() } else { end };
                self.branch(c, tb, fb);
                self.b.switch_to(tb);
                self.stmt(a);
                self.at(s.pos);
                self.b.br(end, vec![]);
                if let Some(b) = b {
                    self.b.switch_to(fb);
                    self.stmt(b);
                    self.at(s.pos);
                    self.b.br(end, vec![]);
                }
                self.b.switch_to(end);
            }
            SK::While(c, body) => {
                let head = self.new_block();
                let bb = self.new_block();
                let exit = self.new_block();
                self.at(s.pos);
                self.b.br(head, vec![]);
                self.b.switch_to(head);
                self.marker(c.pos);
                self.branch(c, bb, exit);
                self.b.switch_to(bb);
                self.breaks.push(exit);
                self.conts.push(head);
                self.stmt(body);
                self.breaks.pop();
                self.conts.pop();
                self.at(s.pos);
                self.b.br(head, vec![]);
                self.b.switch_to(exit);
            }
            SK::DoWhile(body, c) => {
                let bb = self.new_block();
                let cb = self.new_block();
                let exit = self.new_block();
                self.at(s.pos);
                self.b.br(bb, vec![]);
                self.b.switch_to(bb);
                self.breaks.push(exit);
                self.conts.push(cb);
                self.stmt(body);
                self.breaks.pop();
                self.conts.pop();
                self.at(c.pos);
                self.b.br(cb, vec![]);
                self.b.switch_to(cb);
                self.marker(c.pos);
                self.branch(c, bb, exit);
                self.b.switch_to(exit);
            }
            SK::For(init, c, inc, body, scope) => {
                let old = self.b.scope;
                self.b.scope = self.scope_map[*scope as usize];
                if let Some(i) = init {
                    self.stmt(i);
                    self.live();
                }
                let head = self.new_block();
                let bb = self.new_block();
                let ib = self.new_block();
                let exit = self.new_block();
                self.at(s.pos);
                self.b.br(head, vec![]);
                self.b.switch_to(head);
                match c {
                    Some(c) => {
                        self.marker(c.pos);
                        self.branch(c, bb, exit);
                    }
                    None => {
                        self.at(s.pos);
                        self.b.br(bb, vec![]);
                    }
                }
                self.b.switch_to(bb);
                self.breaks.push(exit);
                self.conts.push(ib);
                self.stmt(body);
                self.breaks.pop();
                self.conts.pop();
                self.at(s.pos);
                self.b.br(ib, vec![]);
                self.b.switch_to(ib);
                if let Some(e) = inc {
                    self.marker(e.pos);
                    self.effect(e);
                }
                self.at(s.pos);
                self.b.br(head, vec![]);
                self.b.switch_to(exit);
                self.b.scope = old;
            }
            SK::Switch(e, body) => {
                self.marker(s.pos);
                let v = self.rv(e);
                let dispatch = self.b.cur;
                let exit = self.new_block();
                let first = self.new_block();
                self.b.switch_to(first);
                self.switches.push(SwitchCx { ty: e.ty.clone(), cases: Vec::new(), default: None });
                self.breaks.push(exit);
                self.stmt(body);
                self.breaks.pop();
                let sw = self.switches.pop().unwrap();
                self.at(s.pos);
                self.b.br(exit, vec![]);
                // The dead block before the first label never runs.
                self.b.switch_to(first);
                self.b.unreachable();
                self.b.switch_to(dispatch);
                self.at(s.pos);
                self.b.switch(v, sw.cases, sw.default.unwrap_or(exit));
                self.b.switch_to(exit);
            }
            SK::Break => {
                self.marker(s.pos);
                match self.breaks.last() {
                    Some(&b) => self.b.br(b, vec![]),
                    None => self.err(s.pos, "'break' outside a loop or switch"),
                }
            }
            SK::Continue => {
                self.marker(s.pos);
                match self.conts.last() {
                    Some(&b) => self.b.br(b, vec![]),
                    None => self.err(s.pos, "'continue' outside a loop"),
                }
            }
            SK::Goto(n) => {
                self.marker(s.pos);
                let blk = self.label_block(n, s.pos);
                self.at(s.pos);
                self.b.br(blk, vec![]);
            }
            SK::Return(e) => {
                self.marker(s.pos);
                match e {
                    Some(e) if e.ty.is_struct() => {
                        let src = self.addr(e);
                        self.at(s.pos);
                        let n = self.i16c(self.cx.size(&e.ty) as i64);
                        if let Some(dst) = self.sret {
                            self.b.intrinsic(Intr::MemCpy, vec![dst, src, n]);
                        }
                        self.b.ret(None);
                    }
                    Some(e) => {
                        let v = self.ex(e);
                        self.at(s.pos);
                        match (self.b.f.ret, v) {
                            (Some(t), Some(v)) => {
                                let v = self.b.resize(v, t, is_signed(&e.ty));
                                self.b.ret(Some(v));
                            }
                            (Some(t), None) => {
                                let z = self.b.iconst(t, 0);
                                self.b.ret(Some(z));
                            }
                            (None, _) => self.b.ret(None),
                        }
                    }
                    None => match self.b.f.ret {
                        Some(t) => {
                            let z = self.b.iconst(t, 0);
                            self.b.ret(Some(z));
                        }
                        None => self.b.ret(None),
                    },
                }
            }
            SK::Empty | SK::Block(..) | SK::Label(..) | SK::Case(..) | SK::Default(..) => self.stmt(s),
        }
    }

    fn init_local(&mut self, idx: u32, entries: &[InitEntry], pos: Pos) {
        let ty = self.fd.locals[idx as usize].ty.clone();
        let slot = self.slots[idx as usize];
        let vol = ty.vol;
        if ty.is_scalar() {
            if let Some(InitEntry { e, .. }) = entries.last() {
                let v = self.rv(e);
                self.at(pos);
                let p = self.b.slot_addr(slot);
                self.b.store(p, v, vol);
            }
            return;
        }
        let size = self.cx.size(&ty);
        // Constant aggregates are copied from a constant template.
        let constant = entries.iter().all(|x| {
            x.ty.is_scalar()
                && match const_eval(&x.e, &self.cx.tu.structs) {
                    Some(CVal::Int(_)) => true,
                    Some(CVal::Addr(..)) => self.cx.size(&x.ty) == 2 && x.bf.is_none(),
                    None => false,
                }
        });
        if constant && size > 4 && entries.len() > 2 {
            if let Some(init) = self.cx.init_bytes(size, entries) {
                let k = self.cx.ntemplates;
                self.cx.ntemplates += 1;
                let name = format!("init.{}.{k}", self.cx.ti);
                self.cx.m.globals.push(Global {
                    name: name.clone(),
                    symbol: format!("__init{}_{k}", self.cx.ti + 1),
                    size: size as u16,
                    align: 1,
                    init: Some(init),
                    konst: true,
                    volatile: false,
                    internal: true,
                    dbg: None,
                    external: false,
                });
                self.at(pos);
                let d = self.b.slot_addr(slot);
                let s = self.b.addr(&name, 0);
                let n = self.i16c(size as i64);
                self.b.intrinsic(Intr::MemCpy, vec![d, s, n]);
            }
            return;
        }
        // Zero what the entries do not cover (a bit-field covers only some
        // bits of its unit).
        let mut covered = vec![false; size as usize];
        for x in entries.iter().filter(|x| x.bf.is_none()) {
            for k in x.off..(x.off + self.cx.size(&x.ty)).min(size) {
                covered[k as usize] = true;
            }
        }
        if covered.iter().any(|c| !c) {
            self.at(pos);
            let d = self.b.slot_addr(slot);
            let z = self.b.iconst(Ty::I8, 0);
            let n = self.i16c(size as i64);
            self.b.intrinsic(Intr::MemSet, vec![d, z, n]);
        }
        for x in entries {
            let (off, t, e) = (&x.off, &x.ty, &x.e);
            if let Some(bf) = x.bf {
                let v = self.rv(e);
                self.at(e.pos);
                let d = self.b.slot_addr(slot);
                let d = self.offset(d, *off);
                self.bf_insert(d, v, t, &bf, vol, None);
            } else if t.is_struct() {
                let src = self.addr(e);
                self.at(e.pos);
                let d = self.b.slot_addr(slot);
                let d = self.offset(d, *off);
                let n = self.i16c(self.cx.size(t) as i64);
                self.b.intrinsic(Intr::MemCpy, vec![d, src, n]);
            } else {
                let v = self.rv(e);
                self.at(e.pos);
                let d = self.b.slot_addr(slot);
                let d = self.offset(d, *off);
                self.b.store(d, v, vol);
            }
        }
    }

    /// The hidden parameter of a variadic function (the address of its
    /// variadic arguments): its local.
    fn va_local(&mut self) -> Option<u32> {
        let fd = self.fd;
        if fd.ty.variadic { fd.params.last().copied() } else { None }
    }

    /// `va_arg(ap, t)`: the address of the argument (`ap`'s value) and its
    /// size; `ap` moves past it.
    fn va_next(&mut self, ap: &Expr, t: &CType, pos: Pos) -> (Value, u32) {
        let size = if t.is_struct() { self.cx.size(t) } else { self.cx.size(&promote(t)) }.max(1);
        let p = self.addr(ap);
        self.at(pos);
        let cur = self.b.load(Ty::Ptr, p, ap.ty.vol);
        let n = self.i16c(size as i64);
        let next = self.b.ptradd(cur, n);
        self.b.store(p, next, ap.ty.vol);
        (cur, size)
    }

    /// The address of a bit-field's storage unit.
    fn bf_addr(&mut self, base: &Expr, off: u32, pos: Pos) -> Value {
        if let EK::Global(n) = &base.k {
            self.at(pos);
            return self.gaddr(n, off as i32);
        }
        let b = self.addr(base);
        self.at(pos);
        self.offset(b, off)
    }

    /// A bit-field's value from its storage unit `raw`: its bits, extended
    /// by its signedness, as the value type `vt`.
    fn bf_extract(&mut self, raw: Value, bf: &BitField, vt: &CType) -> Value {
        let ut = bf.unit_ty();
        let bits = (bf.unit() * 8) as i64;
        let (bit, w) = (bf.bit as i64, bf.width as i64);
        let v = if bf.signed {
            let v = if bits - bit - w > 0 {
                let k = self.b.iconst(ut, bits - bit - w);
                self.b.bin(BinOp::Shl, raw, k)
            } else {
                raw
            };
            if bits - w > 0 {
                let k = self.b.iconst(ut, bits - w);
                self.b.bin(BinOp::AShr, v, k)
            } else {
                v
            }
        } else {
            let v = if bit > 0 {
                let k = self.b.iconst(ut, bit);
                self.b.bin(BinOp::LShr, raw, k)
            } else {
                raw
            };
            if bit + w < bits {
                let m = self.b.iconst(ut, bf.mask() as i64);
                self.b.bin(BinOp::And, v, m)
            } else {
                v
            }
        };
        match vt.ir() {
            Some(t) => self.b.resize(v, t, bf.signed),
            None => v,
        }
    }

    /// Store `v` (a value of the field's value type `vt`) into a
    /// bit-field whose unit is at `p` (`old`: the unit, already loaded).
    /// Returns the value the field now reads as (truncated to its width).
    fn bf_insert(&mut self, p: Value, v: Value, vt: &CType, bf: &BitField, vol: bool, old: Option<Value>) -> Value {
        let ut = bf.unit_ty();
        let bits = bf.unit() * 8;
        let x = self.b.resize(v, ut, false);
        if bf.bit == 0 && bf.width as u32 == bits {
            self.b.store(p, x, vol);
        } else {
            let old = match old {
                Some(o) => o,
                None => self.b.load(ut, p, vol),
            };
            let umask = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
            let m = bf.mask() << bf.bit;
            let keep = self.b.iconst(ut, (!m & umask) as i64);
            let kept = self.b.bin(BinOp::And, old, keep);
            let fm = self.b.iconst(ut, bf.mask() as i64);
            let mut f = self.b.bin(BinOp::And, x, fm);
            if bf.bit > 0 {
                let k = self.b.iconst(ut, bf.bit as i64);
                f = self.b.bin(BinOp::Shl, f, k);
            }
            let n = self.b.bin(BinOp::Or, kept, f);
            self.b.store(p, n, vol);
        }
        let at0 = BitField { bit: 0, ..*bf };
        self.bf_extract(x, &at0, vt)
    }

    fn offset(&mut self, p: Value, off: u32) -> Value {
        if off == 0 {
            return p;
        }
        let o = self.i16c(off as i64);
        self.b.ptradd(p, o)
    }

    // ------------------------------------------------------------ expressions

    fn effect(&mut self, e: &Expr) {
        let _ = self.ex(e);
    }

    /// The value of a scalar expression.
    fn rv(&mut self, e: &Expr) -> Value {
        match self.ex(e) {
            Some(v) => v,
            None => {
                self.at(e.pos);
                self.i16c(0)
            }
        }
    }

    /// Branch on the truth of a scalar expression.
    fn branch(&mut self, e: &Expr, t: BlockId, f: BlockId) {
        match &e.k {
            EK::LogAnd(a, b) => {
                let mid = self.new_block();
                self.branch(a, mid, f);
                self.b.switch_to(mid);
                self.branch(b, t, f);
            }
            EK::LogOr(a, b) => {
                let mid = self.new_block();
                self.branch(a, t, mid);
                self.b.switch_to(mid);
                self.branch(b, t, f);
            }
            EK::Not(a) => self.branch(a, f, t),
            EK::Num(v) => {
                self.at(e.pos);
                self.b.br(if *v != 0 { t } else { f }, vec![]);
            }
            _ => {
                let c = self.test(e);
                self.at(e.pos);
                self.b.cond_br(c, t, vec![], f, vec![]);
            }
        }
    }

    /// An `i1` that is true when the scalar `e` is non-zero.
    fn test(&mut self, e: &Expr) -> Value {
        match &e.k {
            EK::Cmp(op, l, r) => self.cmp(*op, l, r, e.pos),
            _ => {
                let v = self.rv(e);
                self.at(e.pos);
                let t = self.b.ty(v);
                if t == Ty::I1 {
                    return v;
                }
                let z = self.b.iconst(t, 0);
                self.b.cmp(CmpOp::Ne, v, z)
            }
        }
    }

    fn cmp(&mut self, op: COp, l: &Expr, r: &Expr, pos: Pos) -> Value {
        let a = self.rv(l);
        let b = self.rv(r);
        self.at(pos);
        let uns = l.ty.is_unsigned() || l.ty.is_ptr();
        let op = match (op, uns) {
            (COp::Eq, _) => CmpOp::Eq,
            (COp::Ne, _) => CmpOp::Ne,
            (COp::Lt, true) => CmpOp::Ult,
            (COp::Le, true) => CmpOp::Ule,
            (COp::Gt, true) => CmpOp::Ugt,
            (COp::Ge, true) => CmpOp::Uge,
            (COp::Lt, false) => CmpOp::Slt,
            (COp::Le, false) => CmpOp::Sle,
            (COp::Gt, false) => CmpOp::Sgt,
            (COp::Ge, false) => CmpOp::Sge,
        };
        // Operand types agree after the parser's conversions; be safe.
        let b = if self.b.ty(b) != self.b.ty(a) {
            let t = self.b.ty(a);
            self.b.resize(b, t, is_signed(&r.ty))
        } else {
            b
        };
        self.b.cmp(op, a, b)
    }

    /// Convert a value between C types.
    fn conv(&mut self, v: Value, from: &CType, to: &CType) -> Value {
        if to.is_bool() && !from.is_bool() {
            let t = self.b.ty(v);
            let z = self.b.iconst(t, 0);
            let c = self.b.cmp(CmpOp::Ne, v, z);
            return self.b.resize(c, Ty::I8, false);
        }
        match to.ir() {
            Some(t) => self.b.resize(v, t, is_signed(from)),
            None => v,
        }
    }

    fn binop(op: BOp, unsigned: bool) -> BinOp {
        match op {
            BOp::Add => BinOp::Add,
            BOp::Sub => BinOp::Sub,
            BOp::Mul => BinOp::Mul,
            BOp::Div if unsigned => BinOp::UDiv,
            BOp::Div => BinOp::SDiv,
            BOp::Mod if unsigned => BinOp::URem,
            BOp::Mod => BinOp::SRem,
            BOp::And => BinOp::And,
            BOp::Or => BinOp::Or,
            BOp::Xor => BinOp::Xor,
            BOp::Shl => BinOp::Shl,
            BOp::Shr if unsigned => BinOp::LShr,
            BOp::Shr => BinOp::AShr,
        }
    }

    /// `i * size` as an i16 byte offset.
    fn scaled(&mut self, i: &Expr, size: u32, pos: Pos) -> Value {
        if let EK::Num(v) = i.k {
            self.at(i.pos);
            return self.i16c(v.wrapping_mul(size as i64));
        }
        let v = self.rv(i);
        self.at(pos);
        let v = self.b.resize(v, Ty::I16, is_signed(&i.ty));
        if size == 1 {
            return v;
        }
        let s = self.i16c(size as i64);
        self.b.bin(BinOp::Mul, v, s)
    }

    /// The address of an lvalue or of a struct-valued expression.
    fn addr(&mut self, e: &Expr) -> Value {
        match &e.k {
            EK::Local(i) => {
                self.at(e.pos);
                let s = self.slots[*i as usize];
                self.b.slot_addr(s)
            }
            EK::Global(n) | EK::Func(n) => {
                self.at(e.pos);
                self.gaddr(n, 0)
            }
            EK::Str(k) => {
                let name = self.cx.strname(*k);
                self.at(e.pos);
                self.b.addr(&name, 0)
            }
            EK::Deref(p) => self.rv(p),
            EK::Member(s, off) => {
                if let EK::Global(n) = &s.k {
                    self.at(e.pos);
                    return self.gaddr(n, *off as i32);
                }
                let base = self.addr(s);
                self.at(e.pos);
                self.offset(base, *off)
            }
            _ if e.ty.is_struct() => self.struct_value(e),
            _ => {
                // Not reachable after type checking.
                self.err(e.pos, "internal error: not an lvalue");
                self.at(e.pos);
                self.b.iconst(Ty::Ptr, 0)
            }
        }
    }

    /// Struct-valued rvalues: their address.
    fn struct_value(&mut self, e: &Expr) -> Value {
        match &e.k {
            EK::Call(f, args, ft) => self.call(e, f, args, ft).unwrap_or_else(|| self.b.iconst(Ty::Ptr, 0)),
            EK::Assign(l, r) => {
                let src = self.addr(r);
                let dst = self.addr(l);
                self.at(e.pos);
                let n = self.i16c(self.cx.size(&e.ty) as i64);
                self.b.intrinsic(Intr::MemCpy, vec![dst, src, n]);
                dst
            }
            EK::Comma(a, b) => {
                self.effect(a);
                self.addr(b)
            }
            EK::Cond(..) => self.ex(e).unwrap_or_else(|| self.b.iconst(Ty::Ptr, 0)),
            EK::Cast(x) => self.addr(x),
            EK::VaArg(ap, t) => self.va_next(ap, t, e.pos).0,
            _ => {
                self.err(e.pos, "internal error: unexpected struct expression");
                self.b.iconst(Ty::Ptr, 0)
            }
        }
    }

    fn ex(&mut self, e: &Expr) -> Option<Value> {
        if e.ty.is_struct() {
            if let EK::Cond(c, a, b) = &e.k {
                return self.cond(e, c, a, b);
            }
            return Some(self.addr(e));
        }
        Some(match &e.k {
            EK::Num(v) => {
                self.at(e.pos);
                let t = e.ty.ir().unwrap_or(Ty::I16);
                self.b.iconst(t, *v)
            }
            EK::Local(_) | EK::Global(_) | EK::Deref(_) | EK::Member(..) | EK::Str(_) => {
                if e.ty.is_array() || e.ty.is_func() {
                    return Some(self.addr(e));
                }
                let t = e.ty.ir()?;
                let p = self.addr(e);
                self.at(e.pos);
                self.b.load(t, p, e.ty.vol)
            }
            EK::Func(_) => self.addr(e),
            EK::BitField(base, off, bf) => {
                let p = self.bf_addr(base, *off, e.pos);
                self.at(e.pos);
                let raw = self.b.load(bf.unit_ty(), p, e.ty.vol);
                self.bf_extract(raw, bf, &e.ty)
            }
            EK::VaStart => {
                let li = self.va_local()?;
                self.at(e.pos);
                let p = self.b.slot_addr(self.slots[li as usize]);
                self.b.load(Ty::Ptr, p, false)
            }
            EK::VaArg(ap, t) => {
                let (cur, _) = self.va_next(ap, t, e.pos);
                let pt = if t.is_integer() { promote(t) } else { t.clone() };
                let v = self.b.load(pt.ir()?, cur, false);
                self.conv(v, &pt, t)
            }
            EK::Neg(x) => {
                let v = self.rv(x);
                self.at(e.pos);
                self.b.un(UnOp::Neg, v)
            }
            EK::BitNot(x) => {
                let v = self.rv(x);
                self.at(e.pos);
                self.b.un(UnOp::Not, v)
            }
            EK::Not(x) => {
                let c = self.test(x);
                self.at(e.pos);
                let one = self.b.iconst(Ty::I1, 1);
                let n = self.b.bin(BinOp::Xor, c, one);
                self.b.resize(n, Ty::I16, false)
            }
            EK::Bin(op, l, r) => {
                let a = self.rv(l);
                let b = self.rv(r);
                self.at(e.pos);
                let t = self.b.ty(a);
                let b = if self.b.ty(b) != t { self.b.resize(b, t, is_signed(&r.ty)) } else { b };
                self.b.bin(Self::binop(*op, e.ty.is_unsigned()), a, b)
            }
            EK::Cmp(op, l, r) => {
                let c = self.cmp(*op, l, r, e.pos);
                self.b.resize(c, Ty::I16, false)
            }
            EK::LogAnd(..) | EK::LogOr(..) => {
                let t = self.new_block();
                let f = self.new_block();
                let end = self.b.new_block(&[Ty::I16]);
                self.branch(e, t, f);
                self.at(e.pos);
                self.b.switch_to(t);
                let one = self.i16c(1);
                self.b.br(end, vec![one]);
                self.b.switch_to(f);
                let zero = self.i16c(0);
                self.b.br(end, vec![zero]);
                self.b.switch_to(end);
                self.b.params(end)[0]
            }
            EK::PtrAdd(p, i, size) => {
                let pv = self.rv(p);
                let off = self.scaled(i, *size, e.pos);
                self.at(e.pos);
                self.b.ptradd(pv, off)
            }
            EK::PtrDiff(a, b, size) => {
                let x = self.rv(a);
                let y = self.rv(b);
                self.at(e.pos);
                let x = self.b.resize(x, Ty::I16, false);
                let y = self.b.resize(y, Ty::I16, false);
                let d = self.b.bin(BinOp::Sub, x, y);
                if *size == 1 {
                    d
                } else if size.is_power_of_two() {
                    // An exact division (both point into one array): a
                    // shift, not a call.
                    let s = self.i16c(size.trailing_zeros() as i64);
                    self.b.bin(BinOp::AShr, d, s)
                } else {
                    let s = self.i16c(*size as i64);
                    self.b.bin(BinOp::SDiv, d, s)
                }
            }
            EK::Assign(l, r) if matches!(l.k, EK::BitField(..)) => {
                let EK::BitField(base, off, bf) = &l.k else { unreachable!() };
                let v = self.rv(r);
                let p = self.bf_addr(base, *off, e.pos);
                self.at(e.pos);
                self.bf_insert(p, v, &l.ty, bf, l.ty.vol, None)
            }
            EK::OpAssign(OpA::Bin(bop), l, r, opty) if matches!(l.k, EK::BitField(..)) => {
                let EK::BitField(base, off, bf) = &l.k else { unreachable!() };
                let p = self.bf_addr(base, *off, e.pos);
                let rv = self.rv(r);
                self.at(e.pos);
                let raw = self.b.load(bf.unit_ty(), p, l.ty.vol);
                let old = self.bf_extract(raw, bf, &l.ty);
                let o = self.conv(old, &l.ty, opty);
                let ot = self.b.ty(o);
                let rv = if self.b.ty(rv) != ot { self.b.resize(rv, ot, is_signed(&r.ty)) } else { rv };
                let res = self.b.bin(Self::binop(*bop, opty.is_unsigned()), o, rv);
                let new = self.conv(res, opty, &l.ty);
                self.bf_insert(p, new, &l.ty, bf, l.ty.vol, Some(raw))
            }
            EK::IncDec { pre, delta, e: x } if matches!(x.k, EK::BitField(..)) => {
                let EK::BitField(base, off, bf) = &x.k else { unreachable!() };
                let p = self.bf_addr(base, *off, e.pos);
                self.at(e.pos);
                let raw = self.b.load(bf.unit_ty(), p, x.ty.vol);
                let old = self.bf_extract(raw, bf, &x.ty);
                let new = if x.ty.is_bool() {
                    let o = self.b.resize(old, Ty::I16, false);
                    let d = self.i16c(*delta);
                    let s = self.b.bin(BinOp::Add, o, d);
                    let z = self.i16c(0);
                    let c = self.b.cmp(CmpOp::Ne, s, z);
                    self.b.resize(c, Ty::I8, false)
                } else {
                    let t = self.b.ty(old);
                    let d = self.b.iconst(t, *delta);
                    self.b.bin(BinOp::Add, old, d)
                };
                let stored = self.bf_insert(p, new, &x.ty, bf, x.ty.vol, Some(raw));
                if *pre { stored } else { old }
            }
            EK::Assign(l, r) => {
                let v = self.rv(r);
                let p = self.addr(l);
                self.at(e.pos);
                let t = l.ty.ir()?;
                let v = self.b.resize(v, t, is_signed(&r.ty));
                self.b.store(p, v, l.ty.vol);
                v
            }
            EK::OpAssign(op, l, r, opty) => {
                let p = self.addr(l);
                let rv = self.rv(r);
                self.at(e.pos);
                let t = l.ty.ir()?;
                let old = self.b.load(t, p, l.ty.vol);
                let new = match op {
                    OpA::Ptr(size, sub) => {
                        let mut off = self.b.resize(rv, Ty::I16, is_signed(&r.ty));
                        if *size != 1 {
                            let s = self.i16c(*size as i64);
                            off = self.b.bin(BinOp::Mul, off, s);
                        }
                        if *sub {
                            off = self.b.un(UnOp::Neg, off);
                        }
                        self.b.ptradd(old, off)
                    }
                    OpA::Bin(bop) => {
                        let o = self.conv(old, &l.ty, opty);
                        let ot = self.b.ty(o);
                        let rv = if self.b.ty(rv) != ot { self.b.resize(rv, ot, is_signed(&r.ty)) } else { rv };
                        let res = self.b.bin(Self::binop(*bop, opty.is_unsigned()), o, rv);
                        self.conv(res, opty, &l.ty)
                    }
                };
                self.b.store(p, new, l.ty.vol);
                new
            }
            EK::IncDec { pre, delta, e: x } => {
                let p = self.addr(x);
                self.at(e.pos);
                let t = x.ty.ir()?;
                let old = self.b.load(t, p, x.ty.vol);
                let new = if x.ty.is_ptr() {
                    let d = self.i16c(*delta);
                    self.b.ptradd(old, d)
                } else if x.ty.is_bool() {
                    let o = self.b.resize(old, Ty::I16, false);
                    let d = self.i16c(*delta);
                    let s = self.b.bin(BinOp::Add, o, d);
                    let z = self.i16c(0);
                    let c = self.b.cmp(CmpOp::Ne, s, z);
                    self.b.resize(c, Ty::I8, false)
                } else {
                    let d = self.b.iconst(t, *delta);
                    self.b.bin(BinOp::Add, old, d)
                };
                self.b.store(p, new, x.ty.vol);
                if *pre { new } else { old }
            }
            EK::Cond(c, a, b) => return self.cond(e, c, a, b),
            EK::Comma(a, b) => {
                self.effect(a);
                return self.ex(b);
            }
            EK::Call(f, args, ft) => return self.call(e, f, args, ft),
            EK::Cast(x) => {
                if e.ty.is_void() {
                    self.effect(x);
                    return None;
                }
                let v = self.rv(x);
                self.at(e.pos);
                self.conv(v, &x.ty, &e.ty)
            }
            EK::Decay(x) | EK::Addr(x) => self.addr(x),
            EK::Builtin(bi, args) => {
                let vals: Vec<Value> = args.iter().map(|a| self.rv(a)).collect();
                self.at(e.pos);
                match bi {
                    Builtin::MemCpy => {
                        let n = self.b.resize(vals[2], Ty::I16, false);
                        self.b.intrinsic(Intr::MemCpy, vec![vals[0], vals[1], n]);
                        vals[0]
                    }
                    Builtin::MemSet => {
                        let c = self.b.resize(vals[1], Ty::I8, false);
                        let n = self.b.resize(vals[2], Ty::I16, false);
                        self.b.intrinsic(Intr::MemSet, vec![vals[0], c, n]);
                        vals[0]
                    }
                    Builtin::In => {
                        let p = self.b.resize(vals[0], Ty::I16, false);
                        return self.b.intrinsic(Intr::In, vec![p]);
                    }
                    Builtin::Out => {
                        let p = self.b.resize(vals[0], Ty::I16, false);
                        let v = self.b.resize(vals[1], Ty::I8, false);
                        self.b.intrinsic(Intr::Out, vec![p, v]);
                        return None;
                    }
                    Builtin::Halt => {
                        self.b.intrinsic(Intr::Halt, vec![]);
                        return None;
                    }
                    Builtin::Di => {
                        self.b.intrinsic(Intr::Di, vec![]);
                        return None;
                    }
                    Builtin::Ei => {
                        self.b.intrinsic(Intr::Ei, vec![]);
                        return None;
                    }
                }
            }
        })
    }

    fn cond(&mut self, e: &Expr, c: &Expr, a: &Expr, b: &Expr) -> Option<Value> {
        let rt = if e.ty.is_struct() { Some(Ty::Ptr) } else { e.ty.ir() };
        let tb = self.new_block();
        let fb = self.new_block();
        let end = match rt {
            Some(t) => self.b.new_block(&[t]),
            None => self.new_block(),
        };
        self.branch(c, tb, fb);
        for (blk, x) in [(tb, a), (fb, b)] {
            self.b.switch_to(blk);
            let v = if rt.is_some() { Some(self.rv(x)) } else { self.ex(x) };
            self.at(e.pos);
            match (rt, v) {
                (Some(t), Some(v)) => {
                    let v = self.b.resize(v, t, is_signed(&x.ty));
                    self.b.br(end, vec![v]);
                }
                _ => self.b.br(end, vec![]),
            }
        }
        self.b.switch_to(end);
        rt.map(|_| self.b.params(end)[0])
    }

    fn call(&mut self, e: &Expr, callee: &Expr, args: &[Expr], ft: &FnType) -> Option<Value> {
        let direct = match &callee.k {
            EK::Decay(x) => match &x.k {
                EK::Func(n) => Some(n.clone()),
                _ => None,
            },
            EK::Func(n) => Some(n.clone()),
            _ => None,
        };
        let target = match &direct {
            Some(n) => Callee::Direct(self.cx.irname(n)),
            None => Callee::Indirect(self.rv(callee)),
        };
        let mut vals = Vec::new();
        let mut signs = Vec::new();
        let mut sret = None;
        if ft.ret.is_struct() {
            let size = self.cx.size(&ft.ret).clamp(1, 0xFFFF);
            let s = self.b.f.add_slot(size as u16, 1, "ret.tmp");
            self.at(e.pos);
            let p = self.b.slot_addr(s);
            sret = Some(p);
            vals.push(p);
            signs.push(false);
        }
        let named = if ft.variadic { ft.params.len().min(args.len()) } else { args.len() };
        for a in &args[..named] {
            if a.ty.is_struct() {
                let src = self.addr(a);
                self.at(a.pos);
                let size = self.cx.size(&a.ty).clamp(1, 0xFFFF);
                // The ABI passes an address. C gives the callee its own struct
                // value, so writes through that address must land in a copy.
                let s = self.b.f.add_slot(size as u16, 1, "arg.copy");
                let d = self.b.slot_addr(s);
                let n = self.i16c(size as i64);
                self.b.intrinsic(Intr::MemCpy, vec![d, src, n]);
                vals.push(d);
                signs.push(false);
            } else {
                vals.push(self.rv(a));
                signs.push(is_signed(&a.ty));
            }
        }
        if ft.variadic {
            // The variadic arguments (already promoted) one after the other
            // in a block of the caller's frame, as if pushed right to left:
            // the callee gets its address as a hidden last argument.
            let rest = &args[named..];
            let sizes: Vec<u32> = rest.iter().map(|a| if a.ty.is_scalar() { self.cx.size(&a.ty) } else { self.cx.size(&a.ty).max(1) }).collect();
            let total: u32 = sizes.iter().sum();
            if total == 0 {
                self.at(e.pos);
                let z = self.b.iconst(Ty::Ptr, 0);
                vals.push(z);
            } else {
                let s = self.b.f.add_slot(total.min(0xFFFF) as u16, 1, "va.args");
                let mut off = 0;
                for (a, sz) in rest.iter().zip(&sizes) {
                    if a.ty.is_struct() {
                        let src = self.addr(a);
                        self.at(a.pos);
                        let d = self.b.slot_addr(s);
                        let d = self.offset(d, off);
                        let n = self.i16c(*sz as i64);
                        self.b.intrinsic(Intr::MemCpy, vec![d, src, n]);
                    } else {
                        let v = self.rv(a);
                        self.at(a.pos);
                        let v = match a.ty.ir() {
                            Some(t) if self.b.ty(v) != t => self.b.resize(v, t, is_signed(&a.ty)),
                            _ => v,
                        };
                        let d = self.b.slot_addr(s);
                        let d = self.offset(d, off);
                        self.b.store(d, v, false);
                    }
                    off += sz;
                }
                self.at(e.pos);
                let p = self.b.slot_addr(s);
                vals.push(p);
            }
            signs.push(false);
        }
        let (params, ret) = match &target {
            Callee::Direct(n) => self.cx.sigs.get(n).cloned().unwrap_or_else(|| fn_sig(ft)),
            Callee::Indirect(_) => fn_sig(ft),
        };
        self.at(e.pos);
        if params.len() != vals.len() {
            let n = direct.as_deref().unwrap_or("function");
            self.err(e.pos, format!("wrong number of arguments in a call to '{n}': {} given, {} expected (declare it with a prototype)", vals.len(), params.len()));
            return None;
        }
        for ((v, &t), &s) in vals.iter_mut().zip(&params).zip(&signs) {
            if self.b.ty(*v) != t {
                *v = self.b.resize(*v, t, s);
            }
        }
        let r = self.b.call(target, vals, ret);
        if let Some(p) = sret {
            return Some(p);
        }
        match (r, e.ty.ir()) {
            (Some(v), Some(t)) => Some(self.b.resize(v, t, is_signed(&ft.ret))),
            (None, Some(t)) => Some(self.b.iconst(t, 0)),
            _ => None,
        }
    }
}
