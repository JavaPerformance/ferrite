//! Late lowering of two byte idioms (M10b), after the IR passes and before
//! the back end, for C and BASIC alike:
//!
//! * `1 << n` with a variable `n` whose result is a byte (an `i8` shift,
//!   BASIC's `1 << i` on a UByte, or a 16-bit shift whose uses only read
//!   the low byte: `(uint8_t)(1 << i)`, `near |= 1 << i` on a byte) or
//!   whose count is known to be under 8 (`1 << (r & 3)`): a load from the
//!   runtime's 8-byte table `__zxc_bit8` (module `bits`), guarded by
//!   `n < 8` unless that is known, instead of a call of `__zxc_shl16`
//!   (which links the shift module, 32-bit shifts included).
//! * `x * K` on a byte with a constant `K` when the back end's `mul8`
//!   (`--next`) is off (debug builds, `next = false`): shifts and adds in
//!   the IR, instead of `__zxc_mul16` (which links the multiply module,
//!   32-bit multiplies included). With `mul8` on the back end does the
//!   same in A and nothing changes here.
//!
//! Both run after constant propagation and inlining, so a count that the
//! optimiser turned into a constant is still folded.

use std::collections::HashMap;

use zxc_ir::{BinOp, CastOp, CmpOp, Function, Global, Inst, Module, Op, Ty, Value};

/// The runtime's table of `1 << n` for n = 0..7 (`zxc-rt` asm/bits.asm).
pub const BIT8: &str = "__zxc_bit8";

/// Rewrite the module (see the module comment). `mul8`: the back end
/// multiplies bytes by constants itself.
pub fn run(m: &mut Module, mul8: bool) {
    let mut table = false;
    for f in &mut m.functions {
        if !mul8 {
            mul_consts(f);
        }
        table |= shl_bits(f);
    }
    if table && !m.globals.iter().any(|g| g.name == BIT8) {
        m.globals.push(Global {
            name: BIT8.into(),
            symbol: BIT8.into(),
            size: 8,
            align: 1,
            // (The runtime's bytes, for the interpreter and the checks
            // that read the IR; external: the back end emits nothing.)
            init: Some(vec![zxc_ir::Init::Bytes((0..8).map(|k| 1u8 << k).collect())]),
            konst: true,
            volatile: false,
            internal: false,
            dbg: None,
            external: true,
        });
    }
}

/// Definitions: value -> its operation (block parameters have none).
fn defs(f: &Function) -> HashMap<Value, Op> {
    let mut d = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(r) = i.res {
                d.insert(r, i.op.clone());
            }
        }
    }
    d
}

fn konst(d: &HashMap<Value, Op>, v: Value) -> Option<i64> {
    match d.get(&v) {
        Some(Op::Const(k)) => Some(*k),
        _ => None,
    }
}

/// Every use of every value: (block, instruction index or `None` for the
/// terminator).
fn uses(f: &Function) -> HashMap<Value, Vec<(usize, Option<usize>)>> {
    let mut u: HashMap<Value, Vec<(usize, Option<usize>)>> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, i) in b.insts.iter().enumerate() {
            for v in i.op.uses() {
                u.entry(v).or_default().push((bi, Some(ii)));
            }
        }
        for v in b.term.uses() {
            u.entry(v).or_default().push((bi, None));
        }
    }
    u
}

/// The count is under 8 whatever it holds: a mask of at most 7, a
/// remainder by at most 8, a byte shifted right by 5 or more (through
/// zero-extensions and truncations).
fn under8(d: &HashMap<Value, Op>, f: &Function, v: Value, depth: u32) -> bool {
    if depth > 6 {
        return false;
    }
    match d.get(&v) {
        Some(Op::Const(k)) => (0..8).contains(k),
        Some(Op::Bin(BinOp::And, a, b)) => {
            konst(d, *b).is_some_and(|k| (0..8).contains(&k))
                || konst(d, *a).is_some_and(|k| (0..8).contains(&k))
                || under8(d, f, *a, depth + 1)
                || under8(d, f, *b, depth + 1)
        }
        Some(Op::Bin(BinOp::URem, _, b)) => konst(d, *b).is_some_and(|k| (1..=8).contains(&k)),
        Some(Op::Bin(BinOp::LShr, a, b)) => {
            let bits = f.ty(*a).bytes() as i64 * 8;
            konst(d, *b).is_some_and(|k| k >= bits - 3 && k < 64) || under8(d, f, *a, depth + 1)
        }
        Some(Op::Cast(CastOp::Zext | CastOp::Trunc, a)) => under8(d, f, *a, depth + 1),
        _ => false,
    }
}

/// The value's high byte is known to be zero (a zero-extended byte, a
/// constant below 256, a mask by one).
fn high_zero(d: &HashMap<Value, Op>, f: &Function, v: Value, depth: u32) -> bool {
    if depth > 6 {
        return false;
    }
    match d.get(&v) {
        Some(Op::Const(k)) => (0..256).contains(k),
        Some(Op::Cast(CastOp::Zext, a)) => f.ty(*a) == Ty::I8 || f.ty(*a) == Ty::I1,
        Some(Op::Bin(BinOp::And, a, b)) => high_zero(d, f, *a, depth + 1) || high_zero(d, f, *b, depth + 1),
        _ => false,
    }
}

/// Only the low byte of `v` (16 bits) is read: by truncations to a byte,
/// by ANDs with a value whose high byte is zero, by OR/XOR/AND whose
/// result is read the same way. Debug uses (a variable holding it) and
/// anything else read the whole value.
fn low_byte_only(
    d: &HashMap<Value, Op>,
    u: &HashMap<Value, Vec<(usize, Option<usize>)>>,
    f: &Function,
    v: Value,
    depth: u32,
) -> bool {
    if depth > 4 {
        return false;
    }
    let Some(us) = u.get(&v) else { return true };
    us.iter().all(|&(bi, ii)| {
        let Some(ii) = ii else { return false };
        let i = &f.blocks[bi].insts[ii];
        match (&i.op, i.res) {
            (Op::Cast(CastOp::Trunc, _), Some(r)) => f.ty(r) == Ty::I8,
            (Op::Bin(BinOp::And, a, b), Some(r)) => {
                let other = if *a == v { *b } else { *a };
                high_zero(d, f, other, 0) || low_byte_only(d, u, f, r, depth + 1)
            }
            (Op::Bin(BinOp::Or | BinOp::Xor, ..), Some(r)) => low_byte_only(d, u, f, r, depth + 1),
            _ => false,
        }
    })
}

/// `1 << n` (see the module comment). True when the table is used.
fn shl_bits(f: &mut Function) -> bool {
    let mut used = false;
    loop {
        let d = defs(f);
        let u = uses(f);
        // One shift at a time (positions move as instructions go in).
        let mut found = None;
        'scan: for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, i) in b.insts.iter().enumerate() {
                let (Op::Bin(BinOp::Shl, x, c), Some(r)) = (&i.op, i.res) else { continue };
                let t = f.ty(r);
                if !matches!(t, Ty::I8 | Ty::I16) || konst(&d, *x) != Some(1) || konst(&d, *c).is_some() {
                    continue;
                }
                if !matches!(f.ty(*c), Ty::I8 | Ty::I16) {
                    continue;
                }
                let small = under8(&d, f, *c, 0);
                if t == Ty::I16 && !small && !low_byte_only(&d, &u, f, r, 0) {
                    continue;
                }
                found = Some((bi, ii, r, *c, small));
                break 'scan;
            }
        }
        let Some((bi, ii, r, c, small)) = found else { break };
        used = true;
        let t = f.ty(r);
        let (loc, scope) = (f.blocks[bi].insts[ii].loc, f.blocks[bi].insts[ii].scope);
        let mut new: Vec<Inst> = Vec::new();
        let val = |f: &mut Function, new: &mut Vec<Inst>, ty: Ty, op: Op| {
            let v = f.new_value(ty);
            new.push(Inst { res: Some(v), op, loc, scope });
            v
        };
        let tbl = val(f, &mut new, Ty::Ptr, Op::Addr(BIT8.into(), 0));
        let idx = if f.ty(c) == Ty::I16 { c } else { val(f, &mut new, Ty::I16, Op::Cast(CastOp::Zext, c)) };
        let p = val(f, &mut new, Ty::Ptr, Op::PtrAdd(tbl, idx));
        let mut byte = val(f, &mut new, Ty::I8, Op::Load(p, false));
        if !small {
            // A zero-extended byte count is compared as the byte.
            let cc = match d.get(&c) {
                Some(Op::Cast(CastOp::Zext, c8)) if f.ty(*c8) == Ty::I8 => *c8,
                _ => c,
            };
            let ct = f.ty(cc);
            let eight = val(f, &mut new, ct, Op::Const(8));
            let lt = val(f, &mut new, Ty::I1, Op::Cmp(CmpOp::Ult, cc, eight));
            let zero = val(f, &mut new, Ty::I8, Op::Const(0));
            byte = val(f, &mut new, Ty::I8, Op::Select(lt, byte, zero));
        }
        // The shift becomes the byte (an i8 shift) or its zero-extension;
        // truncations of a 16-bit shift read the byte itself.
        let mut gone: Vec<Value> = Vec::new();
        if t == Ty::I16 {
            for (ubi, uii) in u.get(&r).cloned().unwrap_or_default() {
                let Some(uii) = uii else { continue };
                let ui = &f.blocks[ubi].insts[uii];
                if let (Op::Cast(CastOp::Trunc, _), Some(tr)) = (&ui.op, ui.res)
                    && f.ty(tr) == Ty::I8
                {
                    gone.push(tr);
                }
            }
        }
        let keep_shift = t == Ty::I8 || u.get(&r).is_some_and(|us| us.len() > gone.len());
        let ins = &mut f.blocks[bi].insts;
        if keep_shift {
            ins[ii].op = if t == Ty::I8 { select_or_load(&mut new, byte) } else { Op::Cast(CastOp::Zext, byte) };
        } else {
            ins.remove(ii);
        }
        for (k, n) in new.into_iter().enumerate() {
            ins.insert(ii + k, n);
        }
        if !gone.is_empty() {
            for b in &mut f.blocks {
                b.insts.retain(|i| !i.res.is_some_and(|x| gone.contains(&x)));
                let mut map = |x: Value| if gone.contains(&x) { byte } else { x };
                for i in &mut b.insts {
                    i.op.map_uses(&mut map);
                }
                b.term.map_uses(&mut map);
            }
        }
    }
    used
}

/// The i8 shift's own instruction takes over the last new one (so the
/// shift's value keeps its number and its debug uses).
fn select_or_load(new: &mut Vec<Inst>, byte: Value) -> Op {
    let last = new.pop().expect("new instructions");
    debug_assert_eq!(last.res, Some(byte));
    last.op
}

/// `x * K` on bytes, K a constant: shifts and adds (the back end's
/// `mul8` sequence: double, add x for each set bit below the top one).
fn mul_consts(f: &mut Function) {
    let d = defs(f);
    for b in &mut f.blocks {
        let mut ii = 0;
        while ii < b.insts.len() {
            let i = &b.insts[ii];
            let (Op::Bin(BinOp::Mul, x, y), Some(r)) = (&i.op, i.res) else {
                ii += 1;
                continue;
            };
            if f.vtypes[r.0 as usize] != Ty::I8 {
                ii += 1;
                continue;
            }
            let (x, k) = match (konst(&d, *x), konst(&d, *y)) {
                (_, Some(k)) => (*x, k),
                (Some(k), None) => (*y, k),
                _ => {
                    ii += 1;
                    continue;
                }
            };
            let c = (k as u64) & 0xFF;
            // 0 and powers of two: the back end shifts in A already.
            if c == 0 || c.is_power_of_two() {
                ii += 1;
                continue;
            }
            let (loc, scope) = (i.loc, i.scope);
            let mut new: Vec<Inst> = Vec::new();
            let mut fresh = |vt: &mut Vec<Ty>, op: Op| {
                vt.push(Ty::I8);
                let v = Value(vt.len() as u32 - 1);
                new.push(Inst { res: Some(v), op, loc, scope });
                v
            };
            let last = if c == 0xFF {
                let z = fresh(&mut f.vtypes, Op::Const(0));
                Op::Bin(BinOp::Sub, z, x)
            } else {
                // false: double; true: add x.
                let top = 63 - c.leading_zeros();
                let mut steps: Vec<bool> = Vec::new();
                for bit in (0..top).rev() {
                    steps.push(false);
                    if c >> bit & 1 != 0 {
                        steps.push(true);
                    }
                }
                let mut acc = x;
                let n = steps.len();
                let mut last = None;
                for (s, add_x) in steps.into_iter().enumerate() {
                    let op = Op::Bin(BinOp::Add, acc, if add_x { x } else { acc });
                    if s + 1 == n {
                        last = Some(op);
                    } else {
                        acc = fresh(&mut f.vtypes, op);
                    }
                }
                last.expect("a step")
            };
            let added = new.len();
            b.insts[ii].op = last;
            for (k, n) in new.into_iter().enumerate() {
                b.insts.insert(ii + k, n);
            }
            ii += added + 1;
        }
    }
}
