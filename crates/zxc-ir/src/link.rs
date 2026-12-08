//! Linking modules of one program: a BASIC module and a C module (each
//! frontend compiles all of its files into one module) become one, so the
//! backend sees a whole program (calls between the languages, one call
//! graph, one set of static frames).
//!
//! Functions, globals and externs are referred to by IR name, so merging
//! renumbers only source files and debug types. An extern of one module
//! that the other defines is dropped (the call becomes a direct call of
//! the definition; their signatures must agree). Two definitions of one
//! name are an error (also for C `static` objects: the frontends give
//! their own internal objects distinct prefixes).

use crate::{DbgType, Inst, Loc, Module, TypeId};

fn remap_type(t: &DbgType, base: TypeId) -> DbgType {
    let m = |x: TypeId| x + base;
    match t {
        DbgType::Pointer { to } => DbgType::Pointer { to: to.map(m) },
        DbgType::Array { elem, dims } => DbgType::Array { elem: m(*elem), dims: dims.clone() },
        DbgType::Struct { name, size, fields, union } => DbgType::Struct {
            name: name.clone(),
            size: *size,
            fields: fields.iter().map(|f| zxc_debug::Field { ty: m(f.ty), ..f.clone() }).collect(),
            union: *union,
        },
        DbgType::Function { ret, params } => DbgType::Function { ret: ret.map(m), params: params.iter().map(|p| m(*p)).collect() },
        DbgType::Typedef { name, ty } => DbgType::Typedef { name: name.clone(), ty: m(*ty) },
        DbgType::BitField { ty, bit, bits } => DbgType::BitField { ty: m(*ty), bit: *bit, bits: *bits },
        DbgType::DynArray { elem, dims } => DbgType::DynArray { elem: m(*elem), dims: *dims },
        t => t.clone(),
    }
}

fn remap_loc(l: &mut Loc, base: u32) {
    if !l.is_none() {
        l.file += base;
    }
}

/// Link `b` into `a`.
pub fn link(mut a: Module, b: Module) -> Result<Module, Vec<String>> {
    let mut errors = Vec::new();
    let fbase = a.files.len() as u32;
    let tbase = a.types.len() as TypeId;
    a.files.extend(b.files);
    a.types.extend(b.types.iter().map(|t| remap_type(t, tbase)));
    a.data_banks.extend(b.data_banks.iter().cloned());

    // Names defined by either side.
    let defined = |m: &Module, n: &str| m.functions.iter().any(|f| f.name == n) || m.globals.iter().any(|g| g.name == n && !g.external);
    for f in &b.functions {
        if defined(&a, &f.name) {
            errors.push(format!("{} is defined twice (in two languages of the program)", f.name));
        }
    }
    for g in b.globals.iter().filter(|g| !g.external) {
        if defined(&a, &g.name) {
            errors.push(format!("{} is defined twice (in two languages of the program)", g.name));
        }
    }
    // Signatures of calls across the languages.
    for e in a.externs.iter().chain(&b.externs) {
        let def = a.functions.iter().chain(&b.functions).find(|f| f.name == e.name);
        if let Some(f) = def
            && (f.params != e.params || f.ret != e.ret)
            && e.contract.is_none()
        {
            errors.push(format!(
                "{} is declared with ({:?}) -> {:?} but defined with ({:?}) -> {:?}",
                e.name, e.params, e.ret, f.params, f.ret
            ));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    for mut f in b.functions {
        remap_loc(&mut f.loc, fbase);
        f.dbg_ty = f.dbg_ty.map(|t| t + tbase);
        for v in &mut f.vars {
            v.ty += tbase;
        }
        for blk in &mut f.blocks {
            remap_loc(&mut blk.term_loc, fbase);
            for Inst { loc, .. } in &mut blk.insts {
                remap_loc(loc, fbase);
            }
        }
        a.functions.push(f);
    }
    for mut g in b.globals {
        if let Some((t, l)) = &mut g.dbg {
            *t += tbase;
            remap_loc(l, fbase);
        }
        // An external declaration of something the other side defines.
        if g.external && a.globals.iter().any(|x| x.name == g.name && !x.external) {
            continue;
        }
        if let Some(k) = a.globals.iter().position(|x| x.name == g.name && x.external) {
            a.globals[k] = g;
            continue;
        }
        if g.external && a.globals.iter().any(|x| x.name == g.name) {
            continue;
        }
        a.globals.push(g);
    }
    for e in b.externs {
        if !a.externs.iter().any(|x| x.name == e.name) {
            a.externs.push(e);
        }
    }
    // Externs the merged module defines.
    let names: Vec<String> = a.functions.iter().map(|f| f.name.clone()).collect();
    a.externs.retain(|e| !names.contains(&e.name));
    Ok(a)
}
