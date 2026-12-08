//! Byte-wise 16-bit expressions (M7): an `or`/`xor`/`and` of shifted,
//! zero-extended bytes and constants (the Spectrum's screen address
//! `0x4000 | (y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2 | x >> 3`)
//! is computed one result byte at a time in byte operations, then the two
//! bytes put together as `(zext hi << 8) | zext lo` (two register moves in
//! the backend, `known_bytes`). A byte shifted left by 1-7 splits into
//! its part in each result byte (`t << c` low, `t >> (8 - c)` high); the
//! bits a mask leaves 0 tell which parts are 0, so `(y & 0xC0) << 5` is a
//! high byte `(y & 0xC0) >> 3` and nothing in the low byte. Only trees
//! with such a shift are rewritten (the rest is already cheap). The root
//! keeps its value and location; the old operands go when unused
//! (`simplify`).

use std::collections::HashMap;

use crate::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum B {
    Zero,
    Const(u8),
    /// An i8 value.
    Val(Value),
}

struct Ctx<'a> {
    f: &'a mut Function,
    def: &'a HashMap<Value, Op>,
    new: Vec<Inst>,
    loc: Loc,
    scope: u32,
    shifts: u32,
}

impl Ctx<'_> {
    fn emit(&mut self, t: Ty, op: Op) -> Value {
        let v = self.f.new_value(t);
        self.new.push(Inst { res: Some(v), op, loc: self.loc, scope: self.scope });
        v
    }

    fn k8(&mut self, c: u8) -> Value {
        self.emit(Ty::I8, Op::Const(c as i8 as i64))
    }

    fn konst(&self, v: Value) -> Option<u64> {
        match self.def.get(&v) {
            Some(Op::Const(c)) => Some(*c as u64),
            _ => None,
        }
    }

    /// The bits of an i8 value that may be 1.
    fn mask(&self, v: Value, depth: u32) -> u8 {
        if depth > 8 {
            return 0xFF;
        }
        let k = |x: Value| self.konst(x);
        match self.def.get(&v) {
            Some(Op::Const(c)) => *c as u8,
            Some(Op::Bin(BinOp::And, a, b)) => self.mask(*a, depth + 1) & self.mask(*b, depth + 1),
            Some(Op::Bin(BinOp::Or | BinOp::Xor, a, b)) => self.mask(*a, depth + 1) | self.mask(*b, depth + 1),
            Some(Op::Bin(BinOp::LShr, a, c)) => k(*c).filter(|c| *c < 8).map_or(0xFF, |c| self.mask(*a, depth + 1) >> c),
            Some(Op::Bin(BinOp::Shl, a, c)) => k(*c).filter(|c| *c < 8).map_or(0xFF, |c| self.mask(*a, depth + 1) << c),
            Some(Op::Cast(CastOp::Zext, a)) if self.f.ty(*a) == Ty::I1 => 1,
            _ => 0xFF,
        }
    }

    /// A byte operand as an i8 value (a zero-extended i1 widened).
    fn byte(&mut self, t: Value) -> Value {
        if self.f.ty(t) == Ty::I1 { self.emit(Ty::I8, Op::Cast(CastOp::Zext, t)) } else { t }
    }

    /// (low, high) of an i16 value, or None when it is not made of bytes.
    fn split(&mut self, v: Value, depth: u32) -> Option<(B, B)> {
        if depth > 12 || self.f.ty(v) != Ty::I16 {
            return None;
        }
        let k = |s: &Self, x: Value| s.konst(x);
        let zext_of = |s: &Self, x: Value| match s.def.get(&x) {
            Some(Op::Cast(CastOp::Zext, t)) if matches!(s.f.ty(*t), Ty::I8 | Ty::I1) => Some(*t),
            _ => None,
        };
        let b = |c: u8| if c == 0 { B::Zero } else { B::Const(c) };
        Some(match self.def.get(&v).cloned()? {
            Op::Const(c) => (b(c as u8), b((c >> 8) as u8)),
            Op::Cast(CastOp::Zext, t) if matches!(self.f.ty(t), Ty::I8 | Ty::I1) => {
                let t = self.byte(t);
                (B::Val(t), B::Zero)
            }
            Op::Bin(BinOp::Shl, x, c) => {
                let t = zext_of(self, x)?;
                let c = k(self, c)?;
                let m = self.mask(t, 0);
                let t = self.byte(t);
                self.shifts += 1;
                match c {
                    0 => (B::Val(t), B::Zero),
                    1..=7 => {
                        let lo = if (m << c) & 0xFF == 0 {
                            B::Zero
                        } else {
                            let s = self.k8(c as u8);
                            B::Val(self.emit(Ty::I8, Op::Bin(BinOp::Shl, t, s)))
                        };
                        let hi = if m >> (8 - c) == 0 {
                            B::Zero
                        } else {
                            let s = self.k8(8 - c as u8);
                            B::Val(self.emit(Ty::I8, Op::Bin(BinOp::LShr, t, s)))
                        };
                        (lo, hi)
                    }
                    8 => (B::Zero, B::Val(t)),
                    9..=15 => {
                        let s = self.k8(c as u8 - 8);
                        (B::Zero, B::Val(self.emit(Ty::I8, Op::Bin(BinOp::Shl, t, s))))
                    }
                    _ => (B::Zero, B::Zero),
                }
            }
            Op::Bin(BinOp::LShr, x, c) => {
                let t = zext_of(self, x)?;
                let c = k(self, c)?;
                let t = self.byte(t);
                match c {
                    0 => (B::Val(t), B::Zero),
                    1..=7 => {
                        let s = self.k8(c as u8);
                        (B::Val(self.emit(Ty::I8, Op::Bin(BinOp::LShr, t, s))), B::Zero)
                    }
                    _ => (B::Zero, B::Zero),
                }
            }
            Op::Bin(o @ (BinOp::Or | BinOp::Xor | BinOp::And), x, y) => {
                let (xl, xh) = self.split(x, depth + 1)?;
                let (yl, yh) = self.split(y, depth + 1)?;
                (self.combine(o, xl, yl), self.combine(o, xh, yh))
            }
            _ => return None,
        })
    }

    fn combine(&mut self, o: BinOp, a: B, b: B) -> B {
        let c = |x: u8| if x == 0 { B::Zero } else { B::Const(x) };
        let val = |s: &mut Self, x: B| match x {
            B::Zero => s.k8(0),
            B::Const(k) => s.k8(k),
            B::Val(v) => v,
        };
        match (o, a, b) {
            (BinOp::Or | BinOp::Xor, B::Zero, x) | (BinOp::Or | BinOp::Xor, x, B::Zero) => x,
            (BinOp::And, B::Zero, _) | (BinOp::And, _, B::Zero) => B::Zero,
            (BinOp::And, B::Const(0xFF), x) | (BinOp::And, x, B::Const(0xFF)) => x,
            (_, B::Const(p), B::Const(q)) => c(match o {
                BinOp::Or => p | q,
                BinOp::Xor => p ^ q,
                _ => p & q,
            }),
            _ => {
                let (x, y) = (val(self, a), val(self, b));
                B::Val(self.emit(Ty::I8, Op::Bin(o, x, y)))
            }
        }
    }

    /// The i16 op for (low, high): `(zext hi << 8) | zext lo`.
    fn join(&mut self, lo: B, hi: B) -> Op {
        let part = |s: &mut Self, x: B, high: bool| -> Option<Value> {
            match x {
                B::Zero => None,
                B::Const(k) => Some(s.emit(Ty::I16, Op::Const(if high { (k as i64) << 8 } else { k as i64 }))),
                B::Val(t) => {
                    let z = s.emit(Ty::I16, Op::Cast(CastOp::Zext, t));
                    if high {
                        let eight = s.emit(Ty::I16, Op::Const(8));
                        Some(s.emit(Ty::I16, Op::Bin(BinOp::Shl, z, eight)))
                    } else {
                        Some(z)
                    }
                }
            }
        };
        if let (B::Zero | B::Const(_), B::Zero | B::Const(_)) = (lo, hi) {
            let byte = |x: B| match x {
                B::Const(k) => k as i64,
                _ => 0,
            };
            return Op::Const(byte(hi) << 8 | byte(lo));
        }
        let h = part(self, hi, true);
        let l = part(self, lo, false);
        match (h, l) {
            (Some(h), Some(l)) => Op::Bin(BinOp::Or, h, l),
            (Some(h), None) => Op::Bin(BinOp::Or, h, h),
            (None, Some(l)) => Op::Bin(BinOp::Or, l, l),
            (None, None) => Op::Const(0),
        }
    }
}

/// Rewrite every qualifying tree. Returns true if anything changed.
pub fn run(f: &mut Function) -> bool {
    let mut def: HashMap<Value, Op> = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(r) = i.res {
                def.insert(r, i.op.clone());
            }
        }
    }
    let uses = f.use_counts(false);
    // Roots: or/xor/and of i16 not used only by another such operation
    // (that one is rewritten with it).
    let mut inner = vec![false; f.vtypes.len()];
    for op in def.values() {
        if let Op::Bin(BinOp::Or | BinOp::Xor | BinOp::And, x, y) = op {
            for u in [x, y] {
                if uses[u.0 as usize] == 1 {
                    inner[u.0 as usize] = true;
                }
            }
        }
    }
    let mut changed = false;
    for bi in 0..f.blocks.len() {
        let mut ii = 0;
        while ii < f.blocks[bi].insts.len() {
            let i = &f.blocks[bi].insts[ii];
            let Some(r) = i.res else {
                ii += 1;
                continue;
            };
            if !(matches!(i.op, Op::Bin(BinOp::Or | BinOp::Xor | BinOp::And, ..)) && f.ty(r) == Ty::I16 && !inner[r.0 as usize]) {
                ii += 1;
                continue;
            }
            let (loc, scope) = (i.loc, i.scope);
            let nv = f.vtypes.len();
            let mut cx = Ctx { f, def: &def, new: Vec::new(), loc, scope, shifts: 0 };
            let done = cx.split(r, 0).filter(|_| cx.shifts > 0).map(|(lo, hi)| cx.join(lo, hi));
            let new = std::mem::take(&mut cx.new);
            match done {
                Some(op) => {
                    let n = new.len();
                    let blk = &mut f.blocks[bi];
                    blk.insts[ii].op = op;
                    blk.insts.splice(ii..ii, new);
                    ii += n + 1;
                    changed = true;
                }
                None => {
                    // Nothing emitted stays: drop the values made.
                    f.vtypes.truncate(nv);
                    ii += 1;
                }
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[test]
    fn screen_address_in_bytes() {
        let text = "\
func @a(i8, i8) -> i16 {
b0(%0: i8, %1: i8):
  %2 = const i16 16384
  %3 = const i8 -64
  %4 = const i16 5
  %5 = const i8 7
  %6 = const i16 8
  %7 = and i8 %1, %5
  %8 = zext i16 %7
  %9 = shl i16 %8, %6
  %10 = and i8 %1, %3
  %11 = zext i16 %10
  %12 = shl i16 %11, %4
  %13 = or i16 %2, %12
  %14 = or i16 %13, %9
  %15 = const i8 56
  %16 = const i16 2
  %17 = and i8 %1, %15
  %18 = zext i16 %17
  %19 = shl i16 %18, %16
  %20 = or i16 %14, %19
  %21 = const i8 3
  %22 = lshr i8 %0, %21
  %23 = zext i16 %22
  %24 = or i16 %20, %23
  ret %24
}
";
        let mut m = parse::module(text).unwrap();
        let before = m.clone();
        let f = &mut m.functions[0];
        assert!(super::run(f));
        crate::passes::simplify::run(f);
        verify::module(&m).unwrap();
        // Only the final `<< 8` is a 16-bit shift, and the function is the
        // same for every x and y.
        let text_after = print::module(&m);
        assert_eq!(text_after.matches("shl i16").count(), 1, "{text_after}");
        for x in [0u64, 1, 7, 8, 0x55, 0xAA, 0xF8, 0xFF] {
            for y in 0..=255u64 {
                let want = interp::run(&before, "a", &[x, y]).unwrap().0;
                let got = interp::run(&m, "a", &[x, y]).unwrap().0;
                assert_eq!(got, want, "x={x} y={y}\n{text_after}");
            }
        }
    }
}
