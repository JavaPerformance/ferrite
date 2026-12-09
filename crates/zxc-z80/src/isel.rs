//! Per-function code generation: instruction selection straight from the
//! SSA IR with a register cache (DESIGN.md section 4) and, in release
//! builds, stage-2 register allocation at block boundaries (section 6).
//!
//! Model:
//! * Every value that needs storage has a home in the frame (allocated on
//!   first use). Constants, global/function addresses and frame-slot
//!   addresses are rematerialised instead.
//! * The cache says which value byte each of A B C D E H L holds. A value
//!   is *dirty* while it exists only in registers. 32-bit values live in
//!   their homes only.
//! * Before a register is overwritten, a dirty value that is still needed
//!   (used later in the block or live out of it) and has no other copy
//!   is written to its home.
//! * Stage 2: every coalescing class live across a block boundary has a
//!   boundary location, a register (BC, DE, HL; B, C, D, E, H, L) or its
//!   home. A block starts with its live-in values there, and its end
//!   puts every live-out value and every branch argument in place (a
//!   parallel copy of loads, stores and exchanges: the flags survive).
//!   The locations are chosen by loop depth and use counts, avoiding the
//!   registers the previous attempt's code wrote in the blocks where a
//!   value is live; the cheapest attempt is kept.
//! * The debug profile keeps every class in memory and writes back and
//!   empties the cache at every statement.
//! * Debug info: each variable's location (a register, its home, a
//!   constant) is followed instruction by instruction; a location that
//!   an instruction invalidates ends at that instruction.

use std::collections::{BTreeSet, HashMap};

use zxc_contract::{Contract, Loc as CLoc, RegSet, Width};
use zxc_debug::{FrameReg, flags as lf};
use zxc_ir::{
    BinOp, BlockId, CallConv, Callee, CastOp, CmpOp, DbgVal, Function, Intr, Loc, Module, Op as IOp, Target, Term, Ty, UnOp,
    Value,
};

use crate::minst::{Cc, Imm, MInst, Mn, Op, R8, R16};

mod iyloop;
mod ra;
use crate::{AsmLine, Cfa, Event, Item, Options, VarLoc};

const A: R8 = R8::A;
const B: R8 = R8::B;
const C: R8 = R8::C;
const D: R8 = R8::D;
const E: R8 = R8::E;
const H: R8 = R8::H;
const L: R8 = R8::L;
const HL: R16 = R16::HL;
const DE: R16 = R16::DE;
const BC: R16 = R16::BC;
const ALL8: [R8; 7] = [A, B, C, D, E, H, L];

fn r(x: R8) -> Op {
    Op::R(x)
}
fn rr(x: R16) -> Op {
    Op::RR(x)
}
fn n(v: i64) -> Op {
    Op::Imm(Imm::num(v as i32))
}
fn lab(s: &str) -> Op {
    Op::Label(s.to_string())
}
fn cc(c: Cc) -> Op {
    Op::Cond(c)
}
fn ind(p: R16) -> Op {
    Op::Ind(p)
}

/// Pair containing an 8-bit register (A has none).
fn pair_of(x: R8) -> Option<R16> {
    match x {
        B | C => Some(BC),
        D | E => Some(DE),
        H | L => Some(HL),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reg {
    Empty,
    /// Byte `k` of a value.
    Byte(Value, u8),
}

#[derive(Clone, Debug, PartialEq)]
enum Remat {
    Num(u64),
    Sym(Imm),
    /// Address `IX + d`.
    Frame(i32),
    /// A 16-bit value one byte of which is byte `k` of `src` and the
    /// other 0 (`high`: the high one is `src`'s): `zext t` and
    /// `zext t << 8` whose only use puts bytes together
    /// (`bytes_only16`), so they need no code of their own.
    Byte { src: Value, k: u8, high: bool },
    /// Address `IY + d` (`loop-iy`: the loop pointer in IY, `iyloop`).
    Iy(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Home {
    Static(i32),
    Ix(i16),
}

/// An 8-bit ALU operand.
#[derive(Clone, Debug, PartialEq)]
enum Src {
    Imm(u8),
    Reg(R8),
    Idx(i16),
}

impl Src {
    fn op(&self) -> Op {
        match self {
            Src::Imm(v) => n(*v as i64),
            Src::Reg(x) => r(*x),
            Src::Idx(d) => Op::Idx(R16::IX, *d),
        }
    }
}

/// A 16/32-bit operand: a value or a known number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opnd {
    V(Value),
    N(u64),
}

/// Source of an edge copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CopySrc {
    V(Value),
    /// A temporary home (cycle breaking).
    Tmp(Home, u16),
}

/// A boundary location (stage 2) or a place a parallel copy fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Place {
    R8(R8),
    R16(R16),
    /// A home of this many bytes.
    Mem(Home, u16),
}

/// Where a value pushed across a call (`call-save`) sits in its pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saved {
    Word,
    Hi,
    Lo,
}

/// What a source variable is bound to (`dbg.value`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bind {
    V(Value),
    K(i64),
    Undef,
}

/// A set of values (bits).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VSet(Vec<u64>);

impl VSet {
    fn new(n: usize) -> VSet {
        VSet(vec![0; n.div_ceil(64)])
    }
    fn has(&self, v: Value) -> bool {
        self.0.get(v.0 as usize / 64).is_some_and(|w| w >> (v.0 % 64) & 1 != 0)
    }
    fn set(&mut self, v: Value) {
        self.0[v.0 as usize / 64] |= 1 << (v.0 % 64);
    }
    fn union(&mut self, o: &VSet) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            *a |= b;
        }
    }
    fn iter(&self) -> impl Iterator<Item = Value> + '_ {
        self.0.iter().enumerate().flat_map(|(k, w)| {
            let mut w = *w;
            std::iter::from_fn(move || {
                if w == 0 {
                    return None;
                }
                let i = w.trailing_zeros();
                w &= w - 1;
                Some(Value((k * 64) as u32 + i))
            })
        })
    }
}

/// Liveness at block boundaries (block parameters are defined by their
/// block: they are in neither set of it).
#[derive(Clone, Debug)]
pub(crate) struct Liveness {
    pub live_in: Vec<VSet>,
    pub live_out: Vec<VSet>,
}


/// How the address of a load or store is formed.
enum AddrMode {
    Abs(Imm),
    /// `(ix+d)` (a frame address) or `(iy+d)` (the `loop-iy` pointer).
    Idx(R16, i16),
    Ptr,
}

pub(crate) struct Gen<'a> {
    m: &'a Module,
    f: &'a Function,
    fidx: usize,
    o: &'a Options,
    /// IPRA: what compiled functions (by symbol) really change.
    clob: Option<&'a HashMap<String, RegSet>>,
    ix: bool,
    /// Static frame symbol, or the IX frame size symbol.
    fsym: String,
    pub lines: Vec<AsmLine>,
    regs: [Reg; 7],
    locked: u8,
    in_home: Vec<bool>,
    home: Vec<Option<Home>>,
    next_static: i32,
    next_ix: i32,
    /// IX points this many bytes below the frame's top (an IX frame of
    /// more than 128 bytes; `rebias_ix`). Homes keep their offsets from
    /// the top; the operands are moved when the function is done.
    ix_bias: i32,
    slot_home: Vec<Option<Home>>,
    remat: Vec<Option<Remat>>,
    /// Uses of each value left in the current block (temporarily raised
    /// to keep a value alive).
    remaining: Vec<u32>,
    /// Values live out of the current block.
    live_out_cur: VSet,
    /// Flags hold this i1 value as this condition.
    flags: Option<(Value, Cc)>,
    /// M10a (`djnz`): Z (and S) were set from this byte by the last
    /// flag-changing instruction (`dec r`, an ALU result in A), so `v ==
    /// 0` needs no test.
    zf: Option<Value>,
    raw: bool,
    sp_off: i16,
    ix_ready: bool,
    cfa_override: Option<Cfa>,
    loc: Loc,
    scope: u32,
    line_flags: u8,
    events: Vec<Event>,
    nlabel: u32,
    cur_block: BlockId,
    cur_inst: usize,
    next_block: Option<BlockId>,
    pub runtime: BTreeSet<String>,
    pub declares: Vec<(u32, VarLoc)>,
    pub frame_size: u16,
    errors: Vec<String>,
    /// Bytes of stack parameters.
    stack_params: i32,
    /// Where a static frame's copy of the stack parameters starts (each
    /// a 2-byte slot: a Boriel byte parameter's home is the slot's high
    /// byte).
    stack_block: Option<i32>,
    /// Operands of the instruction being lowered: kept until its result
    /// is written.
    pins: Vec<Value>,
    /// The same, not cleared when the result is written: a register
    /// holding one is never "spare" while the instruction is lowered (a
    /// store's value is read after its address register is changed).
    inst_uses: Vec<Value>,
    /// Coalescing class of every value (the representative's index):
    /// values of one class share a home and a boundary location.
    pub(crate) class: Vec<u32>,
    /// The value whose content each class home holds (debug locations).
    home_val: Vec<Option<Value>>,
    /// Boundary location of each class (by representative); `None`: its
    /// home.
    pub(crate) bloc: Vec<Option<Place>>,
    pub(crate) live: Option<Liveness>,
    /// Loop depth of every block.
    pub(crate) depth: Vec<u32>,
    /// Weight of every block's code for the register search: `weight` of
    /// its loop depth, or (`loop-freq`) its estimated executions
    /// (`ra::block_freq`).
    pub(crate) bw: Vec<u64>,
    /// Register allocation round 2 (`chain-walk`): HL holds `p + k` after
    /// a word store through `p` walked it, `p` in no register (set by the
    /// store, `walk_in` for the next instruction only), and the value whose
    /// rescue that store skipped.
    walk: Option<(Value, i16)>,
    /// `cold-calls`: the blocks it weighs as rare (there `call-save` pushes
    /// a value across each call rather than storing it once for a run of
    /// calls: 2 bytes a call against 8 or more).
    cold: Vec<bool>,
    walk_in: Option<(Value, i16)>,
    walk_skip: Option<Value>,
    /// `loop-iy`: the loop pointer kept in IY, and the home of the
    /// caller's IY.
    iy: Vec<iyloop::IyLoop>,
    iy_home: Option<Home>,
    /// M10a `djnz`: loop counters that count down to zero (a header
    /// parameter `c`, the latch going back while `c - 1 != 0`), with the
    /// latch block: the register search tries B for them first.
    pub(crate) djnz_ctr: Vec<(Value, BlockId)>,
    /// Register allocation round 1 (`fold-load`): the pointer of a byte
    /// load left to its one use, an ALU instruction that reads the byte as
    /// `(hl)`, `(ix+d)` or `(iy+d)` (`plan_folds`), and whether it is
    /// still unloaded.
    fold: Vec<Option<Value>>,
    fold_pending: Vec<bool>,
    /// M10a `contention`: this function's code runs from contended memory
    /// (`Options::contended`): the estimate adds what the ULA holds its
    /// code fetches for (`contention_t2`).
    contended: bool,
    /// Stage-2 feedback: per class (representative), weighted count of
    /// writes to each register while a member was live.
    pub(crate) pen: Vec<[u32; 7]>,
    /// Values defined so far in the current block (live-in included).
    avail: VSet,
    /// (class, register) pairs already charged in the current block.
    charged: Vec<(u32, u8)>,
    /// Estimated cost: T-states of each block's code once, weighted by
    /// loop depth.
    pub(crate) est: u64,
    in_term: bool,
    /// Variables bound in the current block, and the location each was
    /// last reported at.
    bound: Vec<(u32, Bind)>,
    shown: Vec<(u32, VarLoc)>,
    /// Bindings at every block entry (from the IR).
    in_bind: Vec<Vec<(u32, Bind)>>,
    track: bool,
    /// Stage-2 boundary locations requested for this attempt.
    want: Option<Vec<Option<Place>>>,
    /// A later attempt of the register search (`with_blocs`), not the
    /// first compile (M8.1: see `load_byte`).
    searching: bool,
    /// Per block: the values (live in or parameters) whose homes hold
    /// them on every edge emitted so far into it, and those edges' source
    /// blocks.
    edge_mem: Vec<Option<VSet>>,
    edge_from: Vec<Vec<BlockId>>,
    preds: Vec<Vec<BlockId>>,
    /// Registers written (or given up) since the current IR instruction
    /// started: possibly temporaries the cache does not record.
    touched: u8,
    /// Registers the contract routine being called changes: a live value
    /// must not be moved there while its arguments are placed.
    doomed: u8,
    /// Bindings made at a statement start, before its first instruction:
    /// they take effect after it (at the statement start the variable
    /// still has its old value).
    deferred: Vec<(u32, Bind)>,
    /// Hand-written routines pasted in so far (label prefixes, sites).
    inline_sites: u32,
    /// Bytes of 16-bit values known from their definitions (`known_bytes`).
    kb: Vec<[Option<u8>; 2]>,
    /// M12b `call-save`: values pushed across the call being lowered
    /// (not written back to their homes; popped after the call).
    saved: Vec<Value>,
    /// The same, less the call's own arguments: their registers may be
    /// emptied while the arguments are set up without a write-back.
    saved_free: Vec<Value>,
}

/// The bytes (low, high) of each 16-bit value that its definition fixes
/// whatever its operands (M7, byte-wise code): a zero-extended byte's
/// high byte is 0, a shift left by 8 has a low byte 0, a mask keeps its
/// zero bytes. `Or`/`Xor`/`Add` whose every byte comes from one operand
/// (the other's is 0) then move bytes instead of computing them.
fn known_bytes(f: &Function) -> Vec<[Option<u8>; 2]> {
    let n = f.vtypes.len();
    let mut def: Vec<Option<&IOp>> = vec![None; n];
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(r) = i.res {
                def[r.0 as usize] = Some(&i.op);
            }
        }
    }
    let mut kb: Vec<Option<[Option<u8>; 2]>> = vec![None; n];
    fn go(f: &Function, def: &[Option<&IOp>], kb: &mut Vec<Option<[Option<u8>; 2]>>, v: Value, depth: u32) -> [Option<u8>; 2] {
        if let Some(k) = kb[v.0 as usize] {
            return k;
        }
        let none = [None, None];
        if depth > 24 || !matches!(f.ty(v), Ty::I16 | Ty::Ptr) {
            return none;
        }
        let mut sub = |x: Value| go(f, def, kb, x, depth + 1);
        let konst = |x: Value| match def[x.0 as usize] {
            Some(IOp::Const(c)) => Some(*c as u64 & 0xFFFF),
            _ => None,
        };
        let r = match def[v.0 as usize] {
            Some(IOp::Const(c)) => [Some(*c as u8), Some((*c >> 8) as u8)],
            Some(IOp::Cast(CastOp::Zext, x)) if matches!(f.ty(*x), Ty::I8 | Ty::I1) => [None, Some(0)],
            Some(IOp::Cast(CastOp::IntToPtr | CastOp::PtrToInt, x)) => sub(*x),
            Some(IOp::Bin(BinOp::Shl, x, c)) => match konst(*c) {
                Some(8) => [Some(0), sub(*x)[0]],
                Some(9..=15) => [Some(0), None],
                Some(16..) => [Some(0), Some(0)],
                _ => none,
            },
            Some(IOp::Bin(BinOp::LShr, x, c)) => match konst(*c) {
                Some(8) => [sub(*x)[1], Some(0)],
                Some(9..=15) => [None, Some(0)],
                Some(16..) => [Some(0), Some(0)],
                _ => none,
            },
            Some(IOp::Bin(o @ (BinOp::And | BinOp::Or | BinOp::Xor), x, y)) => {
                let (a, b) = (sub(*x), sub(*y));
                let mut r = none;
                for k in 0..2 {
                    r[k] = match (o, a[k], b[k]) {
                        (BinOp::And, Some(0), _) | (BinOp::And, _, Some(0)) => Some(0),
                        (BinOp::And, Some(p), Some(q)) => Some(p & q),
                        (BinOp::Or, Some(p), Some(q)) => Some(p | q),
                        (BinOp::Xor, Some(p), Some(q)) => Some(p ^ q),
                        _ => None,
                    };
                }
                r
            }
            _ => none,
        };
        kb[v.0 as usize] = Some(r);
        r
    }
    (0..n).map(|v| go(f, &def, &mut kb, Value(v as u32), 0)).collect()
}

/// `x | y`, `x ^ y`, `x + y` whose bytes each come from one operand
/// (`bytes_only16`): (base, other, the low byte is other's).
fn bytes_split(kb: &[[Option<u8>; 2]], x: Value, y: Value) -> Option<(Value, Value, bool)> {
    let z = |a: Value, k: usize| kb.get(a.0 as usize).is_some_and(|b| b[k] == Some(0));
    let (base, other) = if z(y, 1) {
        (x, y)
    } else if z(x, 1) {
        (y, x)
    } else {
        return None;
    };
    if z(other, 0) {
        Some((base, other, false))
    } else if z(base, 0) {
        Some((base, other, true))
    } else {
        None
    }
}

/// The values `bytes_only16` reads bytes from without their own code:
/// `zext t` (t a byte) and `zext t << 8`, used once, by such an
/// operation in the same block. (`Remat::Byte`; the zext keeps `t` live
/// until that use.)
///
/// A block parameter or branch argument `t` (whose home its coalescing
/// class shares) only with `lazy_phi` (register allocation round 1,
/// opt-in), and then only when no value of such a class is defined
/// between the zext and its use: `(hi << 8) | lo` of two loop-carried
/// bytes is `ld h,b / ld l,c`, not `zext lo` built in HL, written home
/// when `hi` needs H and its low byte read back.
fn lazy_bytes(f: &Function, kb: &[[Option<u8>; 2]], lazy_phi: bool) -> Vec<Option<Remat>> {
    let n = f.vtypes.len();
    let mut out: Vec<Option<Remat>> = vec![None; n];
    let uses = f.use_counts(false);
    let mut phi = vec![false; n];
    for b in &f.blocks {
        for p in &b.params {
            phi[p.0 as usize] = true;
        }
        for t in b.term.targets() {
            for a in &t.args {
                phi[a.0 as usize] = true;
            }
        }
    }
    for b in &f.blocks {
        let here: HashMap<Value, (usize, &IOp)> = b.insts.iter().enumerate().filter_map(|(k, i)| Some((i.res?, (k, &i.op)))).collect();
        let op = |u: &Value| here.get(u).map(|x| x.1);
        let zext_byte = |u: Value| match op(&u) {
            Some(IOp::Cast(CastOp::Zext, t)) if f.ty(*t) == Ty::I8 && f.ty(u) == Ty::I16 && uses[u.0 as usize] == 1 => Some(*t),
            _ => None,
        };
        for (j, i) in b.insts.iter().enumerate() {
            let IOp::Bin(BinOp::Or | BinOp::Xor | BinOp::Add, x, y) = &i.op else { continue };
            if x == y || i.res.is_none_or(|r| f.ty(r) != Ty::I16) {
                continue;
            }
            let is_const = |u: &Value| matches!(op(u), Some(IOp::Const(_)));
            if is_const(x) || is_const(y) || bytes_split(kb, *x, *y).is_none() {
                continue;
            }
            // (pieces, src) per operand.
            let mut cand: Vec<(Vec<Value>, Value)> = Vec::new();
            for u in [*x, *y] {
                if let Some(t) = zext_byte(u) {
                    cand.push((vec![u], t));
                } else if let Some(IOp::Bin(BinOp::Shl, z, c)) = op(&u)
                    && uses[u.0 as usize] == 1
                    && matches!(op(c), Some(IOp::Const(8)))
                    && let Some(t) = zext_byte(*z)
                {
                    cand.push((vec![*z, u], t));
                }
            }
            // `t` lives on to the use, longer than the IR says: it must not
            // share a home with another value (`coalesce` joins block
            // parameters and branch arguments only).
            for (vs, t) in cand {
                if phi[t.0 as usize] {
                    let from = here.get(&vs[0]).map_or(j, |x| x.0);
                    if !lazy_phi || b.insts[from + 1..j].iter().any(|m| m.res.is_some_and(|r| phi[r.0 as usize])) {
                        continue;
                    }
                }
                for (n, v) in vs.iter().enumerate() {
                    let high = vs.len() == 2 && n == 1;
                    out[v.0 as usize] = Some(Remat::Byte { src: t, k: 0, high });
                }
            }
        }
    }
    out
}

/// M10a `contention`: twice the T-states an instruction is held for on
/// average when its code is in contended memory (the 128K's odd banks,
/// the +2A's banks 4-7, $4000-$7FFF): each byte fetched and each internal
/// cycle with the program counter on the bus (a taken JR or DJNZ: 5; an
/// `(ix+d)` access: 5, or 2 with an immediate or a CB prefix; CALL: 1) is
/// one check, held 6..0 T when the ULA reads the screen, about a third of
/// the frame: 1.5 T a fetch and 3 T an internal cycle (where checks come
/// in a row, each one is held longer). Data accesses are not counted
/// (homes and tables are in main memory).
pub(crate) fn contention_t2(i: &MInst) -> u64 {
    let c = i.cost();
    let idx = i.ops.iter().any(|o| matches!(o, Op::Idx(..)));
    let internal: u64 = match i.mn {
        Mn::Jr | Mn::Djnz => 5,
        Mn::Call => 1,
        _ if idx => match (i.mn, i.ops.as_slice()) {
            (Mn::Ld, [Op::Idx(..), Op::Imm(_)]) => 2,
            (Mn::Rlc | Mn::Rl | Mn::Rrc | Mn::Rr | Mn::Sla | Mn::Sra | Mn::Srl | Mn::Bit | Mn::Set | Mn::Res, _) => 2,
            _ => 5,
        },
        _ => 0,
    };
    3 * c.bytes as u64 + 6 * internal
}

/// M10a `djnz`: the down-counting loop counters of `f` (`zxc_ir::passes::
/// reverse` makes them): a latch `CondBr(c - 1 != 0, header(.., c - 1, ..),
/// exit)` whose header parameter at that position is `c`, a byte.
fn djnz_counters(f: &Function, lp: &zxc_ir::passes::loops::Loops) -> Vec<(Value, BlockId)> {
    let mut def: Vec<Option<&IOp>> = vec![None; f.vtypes.len()];
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(r) = i.res {
                def[r.0 as usize] = Some(&i.op);
            }
        }
    }
    let konst = |v: Value| match def[v.0 as usize] {
        Some(IOp::Const(c)) => Some(*c & 0xFF),
        _ => None,
    };
    let mut out = Vec::new();
    for l in &lp.loops {
        for &latch in &l.latches {
            let Term::CondBr(cv, t, _) = &f.block(latch).term else { continue };
            if t.block != l.header {
                continue;
            }
            let Some(IOp::Cmp(CmpOp::Ne, cn, z)) = def[cv.0 as usize] else { continue };
            if konst(*z) != Some(0) {
                continue;
            }
            let Some(IOp::Bin(BinOp::Add, c, m1)) = def[cn.0 as usize] else { continue };
            if konst(*m1) != Some(0xFF) || f.ty(*c) != Ty::I8 {
                continue;
            }
            let hp = &f.block(l.header).params;
            if let Some(k) = hp.iter().position(|p| p == c)
                && t.args.get(k) == Some(cn)
            {
                out.push((*c, latch));
            }
        }
    }
    out
}

fn affects_flags(i: &MInst) -> bool {
    match i.mn {
        Mn::Ld | Mn::Push | Mn::Exx | Mn::Jp | Mn::Jr | Mn::Djnz | Mn::Halt | Mn::Di | Mn::Ei | Mn::Nop | Mn::Out => false,
        Mn::Pop => matches!(i.ops[0], Op::RR(R16::AF)),
        Mn::Ex => matches!(i.ops[0], Op::RR(R16::AF)),
        Mn::Ret => i.ops.is_empty(),
        Mn::Inc | Mn::Dec => !matches!(i.ops[0], Op::RR(_)),
        Mn::In => !matches!(i.ops[1], Op::Port(_)),
        _ => true,
    }
}

impl<'a> Gen<'a> {
    pub fn new(m: &'a Module, f: &'a Function, fidx: usize, ix: bool, o: &'a Options) -> Gen<'a> {
        let nv = f.vtypes.len();
        let fsym = if ix { format!("__fs{}", f.symbol) } else { crate::frame_symbol(&f.symbol) };
        Gen {
            m,
            f,
            fidx,
            o,
            ix,
            fsym,
            lines: Vec::new(),
            regs: [Reg::Empty; 7],
            locked: 0,
            in_home: vec![false; nv],
            home: vec![None; nv],
            next_static: 0,
            next_ix: 0,
            ix_bias: 0,
            slot_home: Vec::new(),
            remat: vec![None; nv],
            remaining: vec![0; nv],
            live_out_cur: VSet::new(nv),
            flags: None,
            zf: None,
            raw: false,
            sp_off: 0,
            ix_ready: false,
            cfa_override: None,
            loc: f.loc,
            scope: 0,
            line_flags: 0,
            events: Vec::new(),
            nlabel: 0,
            clob: None,
            cur_block: BlockId(0),
            cur_inst: 0,
            next_block: None,
            runtime: BTreeSet::new(),
            declares: Vec::new(),
            frame_size: 0,
            errors: Vec::new(),
            stack_params: 0,
            stack_block: None,
            pins: Vec::new(),
            inst_uses: Vec::new(),
            class: (0..nv as u32).collect(),
            home_val: vec![None; nv],
            bloc: vec![None; nv],
            live: None,
            depth: vec![0; f.blocks.len()],
            bw: vec![1; f.blocks.len()],
            walk: None,
            cold: Vec::new(),
            walk_in: None,
            walk_skip: None,
            iy: Vec::new(),
            iy_home: None,
            djnz_ctr: Vec::new(),
            fold: vec![None; nv],
            fold_pending: vec![false; nv],
            contended: o.contended.contains(&f.name),
            pen: vec![[0; 7]; nv],
            avail: VSet::new(nv),
            charged: Vec::new(),
            est: 0,
            in_term: false,
            bound: Vec::new(),
            shown: Vec::new(),
            in_bind: vec![Vec::new(); f.blocks.len()],
            track: false,
            want: None,
            searching: false,
            edge_mem: vec![None; f.blocks.len()],
            edge_from: vec![Vec::new(); f.blocks.len()],
            preds: f.predecessors(),
            touched: 0,
            doomed: 0,
            deferred: Vec::new(),
            inline_sites: 0,
            kb: known_bytes(f),
            saved: Vec::new(),
            saved_free: Vec::new(),
        }
    }

    /// Ask for these boundary locations (by class representative).
    pub(crate) fn with_blocs(mut self, b: Vec<Option<Place>>) -> Gen<'a> {
        self.want = Some(b);
        self.searching = true;
        self
    }

    pub(crate) fn with_clobbers(mut self, c: Option<&'a HashMap<String, RegSet>>) -> Gen<'a> {
        self.clob = c;
        self
    }

    fn err(&mut self, msg: String) {
        if std::env::var_os("ZXC_ISEL_DEBUG").is_some() {
            eprintln!("== {} in {} (block b{}):", msg, self.f.name, self.cur_block.0);
            for l in &self.lines {
                eprintln!("{}", l.text());
            }
            eprintln!("regs: {:?}", self.regs);
        }
        if !self.errors.contains(&msg) {
            self.errors.push(msg);
        }
    }

    /// A compiler bug: reported at the source position being compiled
    /// (`file:line:col: internal error (please report): ...`).
    fn internal(&mut self, msg: String) {
        let at = match self.m.files.get(self.loc.file as usize) {
            Some(f) if !self.loc.is_none() => format!("{}:{}:{}: ", f.path, self.loc.line, self.loc.col),
            _ => String::new(),
        };
        self.err(format!("{at}internal error (please report): in {}: {msg}", self.f.name));
    }

    // ------------------------------------------------------------ driver

    pub fn run(mut self) -> Result<Gen<'a>, Vec<String>> {
        let f = self.f;
        let order: Vec<BlockId> = f.rpo();
        // Slots (parameter slots: where the caller pushed the argument).
        for s in &f.slots {
            if s.size == 0 || s.param.is_some() {
                self.slot_home.push(None);
                continue;
            }
            let h = self.alloc(s.size);
            self.slot_home.push(Some(h));
        }
        let stack_homes = self.place_stack_params();
        for (k, s) in f.slots.iter().enumerate() {
            if let Some(pi) = s.param {
                match stack_homes.get(pi as usize).copied().flatten() {
                    Some(h) => self.slot_home[k] = Some(h),
                    None => self.err(format!("slot ${k} is parameter {pi}, which is not passed on the stack")),
                }
            }
        }
        // Loop depths and block weights; `loop-iy`: the loop pointer in IY
        // (its header parameter and the addresses off it are IY + d).
        let lp = zxc_ir::passes::loops::Loops::new(f);
        self.bw = if self.o.next.loop_ra { ra::block_freq(f, &lp) } else { lp.depth.iter().map(|d| ra::weight(*d)).collect() };
        if self.o.next.loop_ra_iy && !self.o.debug && !self.ix && f.slots.iter().all(|s| s.param.is_none()) {
            self.iy = iyloop::find(f, &lp, &self.bw);
            for y in &self.iy {
                self.remat[y.p.0 as usize] = Some(Remat::Iy(0));
            }
        }
        // Register allocation round 2 (`cold-calls`): rare calls inside
        // loops that walk a table through IY (game objects: a call there
        // is an event) weigh one loop level less. Not in IX frames, where
        // `call-save` does not push: the saves around the rare calls would
        // be stores.
        if self.o.next.cold_calls && !self.o.next.loop_ra && !self.o.debug && !self.ix {
            let heads: Vec<BlockId> = self.iy.iter().map(|y| y.header).collect();
            self.cold = ra::cold_calls(f, &lp, &heads, &mut self.bw);
        }
        if self.o.next.djnz && !self.o.debug {
            self.djnz_ctr = djnz_counters(f, &lp);
        }
        self.depth = lp.depth;
        // Rematerialisable values and use counts.
        let lazy = if self.o.debug || !self.o.known_bytes { Vec::new() } else { lazy_bytes(f, &self.kb, self.o.next.lazy_phi) };
        for &b in &order {
            for i in &f.block(b).insts {
                let Some(v) = i.res else { continue };
                let t = f.ty(v);
                if let Some(Some(l)) = lazy.get(v.0 as usize) {
                    self.remat[v.0 as usize] = Some(l.clone());
                    continue;
                }
                let rm = match &i.op {
                    IOp::Const(c) => Some(Remat::Num(t.wrap(*c as u64))),
                    IOp::Addr(name, off) => match crate::symbol_of(self.m, name) {
                        Some(s) => Some(Remat::Sym(Imm::sym(&s, *off))),
                        None => {
                            self.err(format!("unknown symbol {name}"));
                            Some(Remat::Num(0))
                        }
                    },
                    IOp::SlotAddr(s) => match self.slot_home.get(s.0 as usize).copied().flatten() {
                        Some(Home::Static(o)) => Some(Remat::Sym(Imm::sym(&self.fsym, o))),
                        Some(Home::Ix(d)) => Some(Remat::Frame(d as i32)),
                        None => {
                            self.err(format!("slot ${} has no storage", s.0));
                            Some(Remat::Num(0))
                        }
                    },
                    IOp::PtrAdd(a, k) => {
                        let kk = self.remat[k.0 as usize].clone();
                        match (self.remat[a.0 as usize].clone(), kk) {
                            (Some(Remat::Sym(i)), Some(Remat::Num(k))) => {
                                Some(Remat::Sym(Imm { sym: i.sym, off: (i.off + k as u16 as i16 as i32) }))
                            }
                            (Some(Remat::Frame(d)), Some(Remat::Num(k))) => Some(Remat::Frame(d + k as u16 as i16 as i32)),
                            // (the latch's p + step is IY itself once stepped:
                            // `iy_step` lowers its definition)
                            (Some(Remat::Iy(_)), Some(Remat::Num(_))) if self.iy.iter().any(|y| y.next == v) => Some(Remat::Iy(0)),
                            (Some(Remat::Iy(d)), Some(Remat::Num(k))) => Some(Remat::Iy(d + k as u16 as i16 as i32)),
                            (Some(Remat::Num(x)), Some(Remat::Num(k))) => Some(Remat::Num(x.wrapping_add(k) & 0xFFFF)),
                            _ => None,
                        }
                    }
                    IOp::Cast(CastOp::PtrToInt | CastOp::IntToPtr, a) => self.remat[a.0 as usize].clone(),
                    _ => None,
                };
                if t == Ty::F40 {
                    self.err("40-bit floats are not supported by the M1 backend".into());
                }
                self.remat[v.0 as usize] = rm;
            }
        }
        if self.o.next.fold_load && self.s2() {
            self.plan_folds();
        }
        // Liveness, coalescing, loop depths, boundary locations and the
        // variable bindings at block entries.
        for &b in &order {
            let blk = f.block(b);
            for i in &blk.insts {
                if i.op.is_debug() {
                    continue;
                }
                for u in i.op.uses() {
                    self.remaining[u.0 as usize] += 1;
                }
            }
            for u in blk.term.uses() {
                self.remaining[u.0 as usize] += 1;
            }
            self.count_lazy_uses(b);
        }
        let live = liveness(f, &order);
        if !self.o.debug {
            self.coalesce(&order, &live);
        }
        self.live = Some(live);
        if let Some(w) = self.want.take()
            && !self.o.debug
        {
            for (c, p) in w.into_iter().enumerate() {
                if c < self.bloc.len() && self.class[c] == c as u32 {
                    self.bloc[c] = p;
                }
            }
        }
        self.in_bind = bindings(f, &order);
        // Label and entry.
        self.loc = f.loc;
        self.events.push(Event::FuncStart(self.fidx));
        self.label(&f.symbol.clone());
        let body_start = self.lines.len();
        self.ix_ready = self.ix;
        self.sp_off = if self.ix { 0 } else { self.sp_int() };
        self.track = true;
        if !self.iy.is_empty() {
            let h = self.alloc(2);
            self.iy_home = Some(h);
            let o = self.hop(h, 0);
            self.e(Mn::Ld, vec![o, rr(R16::IY)]);
        }
        self.entry();
        for (k, &b) in order.iter().enumerate() {
            self.next_block = order.get(k + 1).copied();
            self.block(b, k == 0);
        }
        self.track = false;
        if let Some(l) = self.lines.last_mut() {
            l.events.push(Event::FuncEnd(self.fidx));
        }
        self.frame_size = if self.ix { self.next_ix as u16 } else { self.next_static as u16 };
        if self.ix && self.next_ix > 128 {
            // (Before M7.1 every home past 128 bytes was (ix-128), and
            // the parallel copies reported a "deadlock".)
            if let Err(e) = self.rebias_ix(body_start) {
                self.err(e);
            }
        }
        // Prologue, spliced in after the label.
        let body = self.lines.split_off(body_start);
        self.ix_ready = false;
        self.prologue();
        let pro_end = self.lines.len();
        self.lines.extend(body);
        if let Some(l) = self.lines[pro_end..].iter_mut().find(|l| matches!(l.item, Item::Inst(_))) {
            l.flags |= lf::PROLOGUE_END;
        }
        if self.ix {
            let size = self.reserved();
            let mut l = AsmLine::raw(Item::Raw(format!("{} equ {size}", self.fsym)));
            l.events.clear();
            self.lines.push(l);
        }
        if self.o.peephole && !self.o.debug {
            crate::peep::run(&mut self.lines);
            if self.o.next.consts && crate::peep::known_consts(&mut self.lines) {
                crate::peep::run(&mut self.lines);
            }
            // M9: HL reuse, then the flag-aware rules (last: `xor a` hides
            // the constant from the rules above).
            let mut again = false;
            if self.o.next.hl_reuse {
                again |= crate::peep::hl_reuse(&mut self.lines);
            }
            if self.o.next.flags {
                again |= crate::peep::flag_rules(&mut self.lines);
            }
            if again {
                crate::peep::run(&mut self.lines);
                if self.o.next.flags {
                    crate::peep::flag_rules(&mut self.lines);
                }
            }
        }
        if self.o.tail_calls && !self.o.debug {
            let escapes = self.f.blocks.iter().any(|b| b.insts.iter().any(|i| matches!(i.op, IOp::SlotAddr(_))));
            crate::peep::tail_calls(&mut self.lines, escapes);
        }
        crate::peep::clear_tail_ok(&mut self.lines);
        relax(&mut self.lines);
        // (register allocation round 2, `jump-thread`: never larger, then
        // relaxed again)
        if self.o.next.jump_thread && self.o.peephole && !self.o.debug && crate::peep::thread_jumps(&mut self.lines) {
            relax(&mut self.lines);
        }
        if self.o.next.djnz && self.o.peephole && !self.o.debug {
            crate::peep::djnz(&mut self.lines);
        }
        if self.errors.is_empty() { Ok(self) } else { Err(self.errors) }
    }

    /// An IX frame of more than 128 bytes: IX is set B bytes below the
    /// frame's top, B the least that puts every (ix+d) operand of the
    /// function in reach (arrays are reached through SP and need none);
    /// every such operand, the frame's CFA and the variable locations
    /// move up by B, and the epilogue puts IX back to the top before
    /// `pop ix`. Functions whose frames fit in 128 bytes are never
    /// changed. Refused when the operands span more than 256 bytes, and
    /// with inline assembler when B is not 0 (it may name (ix+d) itself).
    fn rebias_ix(&mut self, body_start: usize) -> Result<(), String> {
        // (the prologue reads (ix-2) and (ix-1) for a frame this big)
        let (mut lo, mut hi) = (-2i32, -1i32);
        for l in &self.lines[body_start..] {
            if let Item::Inst(i) = &l.item {
                for o in &i.ops {
                    if let Op::Idx(R16::IX, d) = o {
                        lo = lo.min(*d as i32);
                        hi = hi.max(*d as i32);
                    }
                }
            }
        }
        let b = (-128 - lo).max(0);
        if b == 0 {
            return Ok(());
        }
        if hi + b > 127 {
            return Err(format!(
                "frame of {} bytes is too big for an IX frame (recursive or interrupt code): its variables and \
                 arguments span {} bytes, (ix+d) reaches 256; fewer variables live across calls would fit",
                self.next_ix,
                hi - lo + 1
            ));
        }
        let asm = self.f.blocks.iter().any(|bl| bl.insts.iter().any(|i| matches!(i.op, IOp::Asm(_))));
        if asm {
            return Err(format!(
                "frame of {} bytes is too big for an IX frame with inline assembler (recursive or interrupt code; at most 128)",
                self.next_ix
            ));
        }
        let bb = b as i16;
        let mut out = Vec::with_capacity(self.lines.len() + 8);
        for mut l in self.lines.drain(body_start..) {
            if let Item::Inst(i) = &mut l.item {
                for o in &mut i.ops {
                    if let Op::Idx(R16::IX, d) = o {
                        *d += bb;
                    }
                }
            }
            if let Some(c) = &mut l.cfa
                && c.reg == FrameReg::Ix
            {
                c.off += bb;
                c.ix_saved = c.ix_saved.map(|x| x + bb);
            }
            for e in &mut l.events {
                if let Event::Var { loc: VarLoc::Frame(d), .. } = e {
                    *d += bb;
                }
            }
            let epi = matches!(&l.item, Item::Inst(i) if i.mn == Mn::Ld && i.ops == vec![rr(R16::SP), rr(R16::IX)]);
            let cfa = l.cfa;
            out.push(l);
            if epi {
                // SP is IX's (B below the top): IX = SP + B, then SP = IX.
                // The CFA is then SP's with the offsets it had from IX.
                let c = cfa.map(|c| Cfa { reg: FrameReg::Sp, off: c.off, ix_saved: c.ix_saved });
                for (mn, ops) in [
                    (Mn::Ld, vec![rr(R16::IX), n(b as i64)]),
                    (Mn::Add, vec![rr(R16::IX), rr(R16::SP)]),
                    (Mn::Ld, vec![rr(R16::SP), rr(R16::IX)]),
                ] {
                    let mut x = AsmLine::raw(Item::Inst(MInst::new(mn, ops)));
                    x.loc = out.last().unwrap().loc;
                    x.scope = out.last().unwrap().scope;
                    x.cfa = c;
                    out.push(x);
                }
            }
        }
        self.lines.extend(out);
        for (_, l) in &mut self.declares {
            if let VarLoc::Frame(d) = l {
                *d += bb;
            }
        }
        self.ix_bias = b;
        Ok(())
    }

    /// Bytes reserved below IX (even).
    fn reserved(&self) -> i32 {
        (self.next_ix + 1) & !1
    }

    fn ret_abi(&self) -> Option<CLoc> {
        self.f.ret.map(|t| zxc_contract::default_ret_loc(width_of(t)))
    }

    fn arg_locs(&self) -> Vec<CLoc> {
        conv_arg_locs(self.f.attrs.conv, &self.f.params)
    }

    /// Stack parameters: in IX frames they stay where the caller put
    /// them; static frames copy them in the prologue (see prologue()).
    /// Boriel's conventions put a byte in the high half of its word.
    /// Returns each parameter's home if it is on the stack.
    fn place_stack_params(&mut self) -> Vec<Option<Home>> {
        let params = self.f.entry_params().to_vec();
        let locs = self.arg_locs();
        let boriel = self.f.attrs.conv != CallConv::Default;
        let mut soff = 0i32;
        let mut stack_block = None;
        let mut out = vec![None; params.len()];
        for (k, (p, l)) in params.iter().zip(&locs).enumerate() {
            if *l == CLoc::Stack {
                let w = self.w(*p).max(2) as i32;
                let hi = if boriel && self.w(*p) == 1 { 1 } else { 0 };
                let h = if self.ix {
                    Home::Ix((4 + self.far_bias() + soff + hi) as i16)
                } else {
                    let base = *stack_block.get_or_insert(self.next_static);
                    Home::Static(base + soff + hi)
                };
                self.set_home(*p, h);
                self.mark_home(*p);
                out[k] = Some(h);
                soff += w;
            }
        }
        if stack_block.is_some() {
            self.next_static += soff;
        }
        self.stack_block = stack_block;
        self.stack_params = soff;
        out
    }

    /// Bytes between the return address and the stack arguments beyond
    /// a plain call's: 2 for a banked function (the far-call trampoline's
    /// return entry, M8.1), else 0.
    fn far_bias(&self) -> i32 {
        if self.o.far_entry.iter().any(|n| *n == self.f.name) { 2 } else { 0 }
    }

    /// Does this function remove its stack arguments itself (Boriel's
    /// conventions)?
    fn callee_pops(&self) -> bool {
        self.f.attrs.conv != CallConv::Default && !self.f.attrs.asm_pops && self.stack_params > 0
    }

    /// Where the parameters are on entry: registers into the cache (dirty)
    /// or stored right away; stack parameters' homes.
    fn entry(&mut self) {
        let params = self.f.entry_params().to_vec();
        let locs = self.arg_locs();
        for (p, l) in params.iter().zip(&locs) {
            let v = *p;
            match l {
                CLoc::Reg8(x) => {
                    let x = R8::parse(x).unwrap();
                    self.regs[x.idx()] = Reg::Byte(v, 0);
                    if x != A {
                        // Store now (dirty bytes live in A only). The
                        // default ABI passes bytes in E and C (low halves):
                        // the pair store writes the byte and one spare.
                        let pr = pair_of(x).unwrap();
                        let h = self.alloc(2);
                        self.store_pair_raw(pr, h, 0);
                        let h = match h {
                            Home::Static(o) if x == pr.halves().0 => Home::Static(o + 1),
                            Home::Ix(d) if x == pr.halves().0 => Home::Ix(d + 1),
                            h => h,
                        };
                        self.set_home(v, h);
                        self.mark_home(v);
                    }
                }
                CLoc::Reg16(x) => {
                    let p = R16::parse(x).unwrap();
                    let (hi, lo) = p.halves();
                    self.regs[hi.idx()] = Reg::Byte(v, 1);
                    self.regs[lo.idx()] = Reg::Byte(v, 0);
                }
                CLoc::Dehl | CLoc::Bcde => {
                    let (lo, hi) = if *l == CLoc::Dehl { (HL, DE) } else { (DE, BC) };
                    self.store_word(lo, v, 0);
                    self.store_word(hi, v, 1);
                    self.mark_home(v);
                }
                _ => {}
            }
        }
    }

    fn prologue(&mut self) {
        self.loc = self.f.loc;
        self.sp_off = 0;
        if self.f.attrs.interrupt {
            for p in [R16::AF, BC, DE, HL] {
                self.e(Mn::Push, vec![rr(p)]);
            }
            self.e(Mn::Exx, vec![]);
            self.e(Mn::Ex, vec![rr(R16::AF), Op::AfAlt]);
            for p in [R16::AF, BC, DE, HL, R16::IX, R16::IY] {
                self.e(Mn::Push, vec![rr(p)]);
            }
        }
        if self.ix {
            let s = self.sp_off;
            self.e(Mn::Push, vec![rr(R16::IX)]);
            self.cfa_override = Some(Cfa { reg: FrameReg::Sp, off: s + 2, ix_saved: Some(0) });
            self.e(Mn::Ld, vec![rr(R16::IX), n(-self.ix_bias as i64)]);
            self.e(Mn::Add, vec![rr(R16::IX), rr(R16::SP)]);
            self.cfa_override = None;
            self.ix_ready = true;
            let size = self.reserved();
            if size <= 8 {
                for _ in 0..size / 2 {
                    self.e(Mn::Push, vec![rr(R16::AF)]);
                }
            } else if size > 0 {
                // HL may hold the first argument.
                self.e(Mn::Push, vec![rr(HL)]);
                self.e(Mn::Ld, vec![rr(HL), n(2 - size as i64)]);
                self.e(Mn::Add, vec![rr(HL), rr(R16::SP)]);
                self.e(Mn::Ld, vec![rr(R16::SP), rr(HL)]);
                let b = self.ix_bias as i16;
                self.e(Mn::Ld, vec![r(L), Op::Idx(R16::IX, b - 2)]);
                self.e(Mn::Ld, vec![r(H), Op::Idx(R16::IX, b - 1)]);
            }
            self.sp_off = 0;
        } else if self.stack_params > 0 {
            // The slots are copied whole: from the block's start, not the
            // first parameter's home (one byte in for a Boriel byte).
            if let Some(o) = self.stack_block {
                // M12b `stack-args`: the register arguments kept in the
                // main set across the copy by `exx` (the shadow pairs are
                // free at a call: every call may clobber them; LDIR keeps
                // A and changes only flags nobody reads at the entry).
                let exx = self.o.next.stack_args && !self.f.attrs.interrupt;
                if exx {
                    self.e(Mn::Exx, vec![]);
                } else {
                    for p in [R16::AF, BC, DE, HL] {
                        self.e(Mn::Push, vec![rr(p)]);
                    }
                }
                let skip = self.sp_off as i64 + 2 + self.far_bias() as i64;
                self.e(Mn::Ld, vec![rr(HL), n(skip)]);
                self.e(Mn::Add, vec![rr(HL), rr(R16::SP)]);
                self.e(Mn::Ld, vec![rr(DE), Op::Imm(Imm::sym(&self.fsym, o))]);
                self.e(Mn::Ld, vec![rr(BC), n(self.stack_params as i64)]);
                self.e(Mn::Ldir, vec![]);
                if exx {
                    self.e(Mn::Exx, vec![]);
                } else {
                    for p in [HL, DE, BC, R16::AF] {
                        self.e(Mn::Pop, vec![rr(p)]);
                    }
                }
            }
        }
    }

    fn epilogue(&mut self) {
        self.line_flags |= lf::EPILOGUE;
        if self.ix {
            self.e(Mn::Ld, vec![rr(R16::SP), rr(R16::IX)]);
            self.ix_ready = false;
            let s = self.sp_int();
            self.cfa_override = Some(Cfa { reg: FrameReg::Sp, off: s + 2, ix_saved: Some(0) });
            self.e(Mn::Pop, vec![rr(R16::IX)]);
            self.cfa_override = None;
            self.sp_off = s;
        }
        if self.f.attrs.interrupt {
            for p in [R16::IY, R16::IX, HL, DE, BC, R16::AF] {
                self.e(Mn::Pop, vec![rr(p)]);
            }
            self.e(Mn::Exx, vec![]);
            self.e(Mn::Ex, vec![rr(R16::AF), Op::AfAlt]);
            for p in [HL, DE, BC, R16::AF] {
                self.e(Mn::Pop, vec![rr(p)]);
            }
            self.e(Mn::Ei, vec![]);
        }
        if self.callee_pops() {
            // Boriel: the callee removes its arguments (the result
            // registers are kept in the shadow set meanwhile).
            let s = self.sp_off;
            self.e(Mn::Exx, vec![]);
            self.e(Mn::Pop, vec![rr(HL)]);
            for _ in 0..self.stack_params / 2 - 1 {
                self.e(Mn::Pop, vec![rr(BC)]);
            }
            self.e(Mn::Ex, vec![Op::Ind(R16::SP), rr(HL)]);
            self.e(Mn::Exx, vec![]);
            self.e(Mn::Ret, vec![]);
            self.sp_off = s;
            if self.ix {
                self.ix_ready = true;
                self.sp_off = 0;
            }
            return;
        }
        if let Some(h) = self.iy_home {
            let o = self.hop(h, 0);
            self.e(Mn::Ld, vec![rr(R16::IY), o]);
        }
        self.e(Mn::Ret, vec![]);
        if self.ix {
            self.ix_ready = true;
            self.sp_off = 0;
        }
    }

    /// Bytes the interrupt prologue pushed (IX frames: before IX).
    fn sp_int(&self) -> i16 {
        if self.f.attrs.interrupt { 20 } else { 0 }
    }

    /// Variable locations at a block start (the bindings all predecessors
    /// agree on; values there are in their homes).
    fn label_pending_entry_vars(&mut self, b: BlockId) {
        let binds = self.in_bind[b.0 as usize].clone();
        for (var, bind) in binds {
            let loc = match bind {
                Bind::K(c) => VarLoc::Const(c),
                Bind::Undef => VarLoc::Undef,
                Bind::V(v) => match self.rm(v).cloned() {
                    Some(Remat::Num(x)) => VarLoc::Const(x as i64),
                    Some(Remat::Sym(i)) => VarLoc::Addr(i),
                    Some(Remat::Frame(_) | Remat::Byte { .. } | Remat::Iy(_)) => VarLoc::Undef,
                    None => match self.home[v.0 as usize].filter(|_| self.in_home[v.0 as usize]) {
                        Some(Home::Static(o)) => VarLoc::Static(Imm::sym(&self.fsym, o)),
                        Some(Home::Ix(d)) => VarLoc::Frame(d),
                        None => VarLoc::Undef,
                    },
                },
            };
            self.events.push(Event::Var { var, loc });
        }
    }

    fn block(&mut self, b: BlockId, entry: bool) {
        let f = self.f;
        let blk = f.block(b);
        self.cur_block = b;
        self.walk = None;
        self.walk_in = None;
        if self.s2() {
            self.enter_block2(b, entry);
            self.bind_block(b);
            if !entry {
                self.loc = blk.insts.first().map_or(blk.term_loc, |i| i.loc);
                self.label(&blabel(b));
            }
        } else if !entry {
            self.flags = None;
        self.zf = None;
            self.regs = [Reg::Empty; 7];
            self.loc = blk.insts.first().map_or(blk.term_loc, |i| i.loc);
            self.label_pending_entry_vars(b);
            self.label(&blabel(b));
            for p in &blk.params {
                self.mark_home(*p);
                self.home_of(*p);
            }
        }
        for (k, i) in blk.insts.iter().enumerate() {
            self.cur_inst = k;
            if !i.loc.is_none() {
                self.loc = i.loc;
            }
            self.scope = i.scope;
            self.touched = 0;
            self.doomed = 0;
            if !i.op.is_debug() {
                // (`fold-load`: a folded load's pointer is used where the
                // byte is, by the ALU instruction)
                let mut uses = if i.res.is_some_and(|v| self.fold_pending[v.0 as usize]) { Vec::new() } else { i.op.uses() };
                let ptrs: Vec<Value> = uses.iter().filter(|u| self.fold_pending[u.0 as usize]).filter_map(|u| self.fold[u.0 as usize]).collect();
                uses.extend(ptrs);
                for u in &uses {
                    self.remaining[u.0 as usize] -= 1;
                }
                self.pins = uses.clone();
                self.inst_uses = uses;
                // (constants and addresses emit no code)
                if !matches!(i.op, IOp::Const(_) | IOp::Addr(..)) {
                    self.walk_in = self.walk.take();
                }
            }
            self.inst(i.res, &i.op);
            if let Some(r) = i.res {
                self.avail.set(r);
            }
            self.pins.clear();
            self.inst_uses.clear();
            self.locked = 0;
        }
        if !blk.term_loc.is_none() {
            self.loc = blk.term_loc;
        }
        self.scope = blk.term_scope;
        self.touched = 0;
        if self.s2() {
            self.term2(&blk.term);
        } else {
            self.term(&blk.term);
        }
        self.locked = 0;
    }

    // ------------------------------------------------------------ lines

    fn cfa(&self) -> Cfa {
        if let Some(c) = self.cfa_override {
            return c;
        }
        if self.ix_ready {
            let b = self.ix_bias as i16;
            Cfa { reg: FrameReg::Ix, off: 2 + self.sp_int() + b, ix_saved: Some(b) }
        } else {
            Cfa { reg: FrameReg::Sp, off: self.sp_off, ix_saved: None }
        }
    }

    fn push_line(&mut self, item: Item) {
        // Inline assembler that is an instruction (not a label, an EQU or
        // a comment) takes the statement flag and the frame like one (the
        // frame as at its start: BASIC's ASM blocks are expected to leave
        // the stack as they found it).
        let asm_inst = match &item {
            Item::Asm(t) => {
                let t = t.trim();
                let lower = t.to_ascii_lowercase();
                !t.is_empty() && !t.starts_with(';') && !t.ends_with(':') && !lower.contains(" equ ")
            }
            _ => false,
        };
        let is_inst = matches!(item, Item::Inst(_)) || asm_inst;
        let mut l = AsmLine { item, loc: self.loc, scope: self.scope, flags: 0, cfa: None, events: Vec::new() };
        if is_inst {
            l.cfa = Some(self.cfa());
            l.flags = std::mem::take(&mut self.line_flags);
        }
        if is_inst || matches!(l.item, Item::Label(_)) {
            l.events = std::mem::take(&mut self.events);
        }
        self.lines.push(l);
    }

    fn e(&mut self, mn: Mn, ops: Vec<Op>) {
        let i = MInst::new(mn, ops);
        if affects_flags(&i) {
            self.flags = None;
            // (`add hl|ix|iy,rr` keeps S, Z and P/V)
            if !matches!((i.mn, i.ops.as_slice()), (Mn::Add, [Op::RR(_), Op::RR(_)])) {
                self.zf = None;
            }
        }
        if self.track && self.s2() {
            self.track_vars();
            let wt = self.bw.get(self.cur_block.0 as usize).copied().unwrap_or(1);
            let held = if self.contended { contention_t2(&i) / 2 } else { 0 };
            self.est += (i.cost().t as u64 + held) * wt;
        }
        let d = i.sp_delta();
        self.push_line(Item::Inst(i));
        self.sp_off -= d;
        if !self.deferred.is_empty() {
            for (var, b) in std::mem::take(&mut self.deferred) {
                self.bound.retain(|(v, _)| *v != var);
                self.bound.push((var, b));
            }
        }
    }

    fn label(&mut self, name: &str) {
        self.zf = None;
        self.push_line(Item::Label(name.to_string()));
    }

    fn new_label(&mut self, p: &str) -> String {
        self.nlabel += 1;
        format!(".{p}{}", self.nlabel)
    }

    fn rt(&mut self, name: &str) {
        self.runtime.insert(name.to_string());
        self.events.push(Event::Call { callee: name.to_string() });
        self.e(Mn::Call, vec![lab(name)]);
    }

    // ------------------------------------------------------------ values

    fn w(&self, v: Value) -> u16 {
        match self.f.ty(v) {
            Ty::I1 | Ty::I8 => 1,
            Ty::I16 | Ty::Ptr => 2,
            Ty::I32 => 4,
            Ty::F40 => 5,
        }
    }

    fn rm(&self, v: Value) -> Option<&Remat> {
        self.remat[v.0 as usize].as_ref()
    }

    fn num(&self, v: Value) -> Option<u64> {
        match self.rm(v) {
            Some(Remat::Num(x)) => Some(*x),
            _ => None,
        }
    }

    fn opnd(&self, v: Value) -> Opnd {
        self.num(v).map_or(Opnd::V(v), Opnd::N)
    }

    fn dirty(&self, v: Value) -> bool {
        !self.in_home[v.0 as usize] && self.rm(v).is_none()
    }

    /// `v` has no use after the current instruction (its operands are
    /// pinned while it is lowered).
    fn dies(&self, v: Value) -> bool {
        self.remaining[v.0 as usize] == 0 && !self.live_out_cur.has(v)
    }

    fn live(&self, v: Value) -> bool {
        self.remaining[v.0 as usize] > 0 || self.pins.contains(&v) || self.live_out_cur.has(v)
    }

    /// `call-save` applies here: release code with a static frame. In an
    /// IX frame (recursion, interrupts) the debugger reads the callers'
    /// variables from their frame slots while a call runs, which a push
    /// or a register the callee keeps would hide, so values go home there.
    fn call_save(&self) -> bool {
        self.o.next.call_save && self.s2() && !self.ix
    }

    fn alloc(&mut self, w: u16) -> Home {
        if self.ix {
            self.next_ix += w as i32;
            Home::Ix(-self.next_ix as i16)
        } else {
            let o = self.next_static;
            self.next_static += w as i32;
            Home::Static(o)
        }
    }

    fn home_of(&mut self, v: Value) -> Home {
        if let Some(h) = self.home[v.0 as usize] {
            return h;
        }
        let c = self.class[v.0 as usize] as usize;
        let h = match self.home[c] {
            Some(h) => h,
            None => {
                let w = self.w(v);
                self.alloc(w)
            }
        };
        self.home[c] = Some(h);
        self.home[v.0 as usize] = Some(h);
        h
    }

    /// `v`'s home holds its value now.
    fn mark_home(&mut self, v: Value) {
        self.in_home[v.0 as usize] = true;
        let c = self.class[v.0 as usize] as usize;
        self.home_val[c] = Some(v);
    }

    /// Stage-2 register allocation is on (release builds).
    fn s2(&self) -> bool {
        self.o.regalloc && !self.o.debug
    }

    fn set_home(&mut self, v: Value, h: Home) {
        let c = self.class[v.0 as usize] as usize;
        self.home[c] = Some(h);
        self.home[v.0 as usize] = Some(h);
    }

    /// Do `a` and `p` share a home (one coalescing class)?
    fn same_home(&self, a: Value, p: Value) -> bool {
        self.rm(a).is_none() && self.class[a.0 as usize] == self.class[p.0 as usize]
    }

    /// Coalesce block arguments with their parameters where their live
    /// ranges do not interfere (SSA: neither is live where the other is
    /// defined), so a loop variable keeps one home and its edge copies
    /// disappear. Classes never mix two source variables (the debugger
    /// would show one in the other's place); debug uses count as uses.
    fn coalesce(&mut self, order: &[BlockId], lv: &Liveness) {
        let f = self.f;
        let nv = f.vtypes.len();
        // Candidates: arguments and parameters that need a home.
        let mut cand = vec![false; nv];
        let mut pairs: Vec<(Value, Value)> = Vec::new();
        for &b in order {
            for t in f.block(b).term.targets() {
                for (a, p) in t.args.iter().zip(&f.block(t.block).params) {
                    if a != p && self.rm(*a).is_none() && self.rm(*p).is_none() && f.ty(*a) != Ty::F40 {
                        cand[a.0 as usize] = true;
                        cand[p.0 as usize] = true;
                        pairs.push((*a, *p));
                    }
                }
            }
        }
        if pairs.is_empty() {
            return;
        }
        let set = |s: &mut [u64], v: Value| s[v.0 as usize / 64] |= 1 << (v.0 % 64);
        let clear = |s: &mut [u64], v: Value| s[v.0 as usize / 64] &= !(1 << (v.0 % 64));
        let live_out: Vec<Vec<u64>> = lv.live_out.iter().map(|x| x.0.clone()).collect();
        // Interference among candidates.
        let mut edges: BTreeSet<(u32, u32)> = BTreeSet::new();
        let mut add = |a: u32, b: u32| {
            if a != b {
                edges.insert((a.min(b), a.max(b)));
            }
        };
        let cands_in = |s: &[u64], cand: &[bool]| -> Vec<u32> {
            let mut v = Vec::new();
            for (k, w) in s.iter().enumerate() {
                let mut w = *w;
                while w != 0 {
                    let i = (k * 64 + w.trailing_zeros() as usize) as u32;
                    if cand[i as usize] {
                        v.push(i);
                    }
                    w &= w - 1;
                }
            }
            v
        };
        for &b in order {
            let bi = b.0 as usize;
            let blk = f.block(b);
            let mut live = live_out[bi].clone();
            for u in blk.term.uses() {
                set(&mut live, u);
            }
            for i in blk.insts.iter().rev().filter(|i| !i.op.is_debug()) {
                if let Some(v) = i.res {
                    if cand[v.0 as usize] {
                        for u in cands_in(&live, &cand) {
                            add(v.0, u);
                        }
                    }
                    clear(&mut live, v);
                }
                for u in i.op.uses() {
                    set(&mut live, u);
                }
            }
            for (k, p) in blk.params.iter().enumerate() {
                if !cand[p.0 as usize] && bi != 0 {
                    continue;
                }
                for u in cands_in(&live, &cand) {
                    add(p.0, u);
                }
                // Parameters are defined together.
                for q in &blk.params[k + 1..] {
                    add(p.0, q.0);
                }
            }
        }
        // Variables of values (u32::MAX - v: several variables).
        let mut var: Vec<Option<u32>> = vec![None; nv];
        for b in &f.blocks {
            for i in &b.insts {
                if let IOp::DbgValue(x, DbgVal::Value(v)) = &i.op {
                    let e = &mut var[v.0 as usize];
                    *e = match *e {
                        None => Some(x.0),
                        Some(y) if y == x.0 => Some(y),
                        _ => Some(u32::MAX - v.0),
                    };
                }
            }
        }
        // Union, smallest representative; members listed per class.
        let mut members: Vec<Vec<u32>> = (0..nv as u32).map(|v| vec![v]).collect();
        let mut cvar = var.clone();
        for (a, p) in pairs {
            let (ca, cp) = (self.class[a.0 as usize], self.class[p.0 as usize]);
            if ca == cp {
                continue;
            }
            let (va, vp) = (cvar[ca as usize], cvar[cp as usize]);
            if va.is_some() && vp.is_some() && va != vp {
                continue;
            }
            let clash = members[ca as usize]
                .iter()
                .any(|x| members[cp as usize].iter().any(|y| edges.contains(&((*x).min(*y), (*x).max(*y)))));
            if clash {
                continue;
            }
            let (keep, gone) = (ca.min(cp), ca.max(cp));
            let moved = std::mem::take(&mut members[gone as usize]);
            for m in &moved {
                self.class[*m as usize] = keep;
            }
            members[keep as usize].extend(moved);
            cvar[keep as usize] = va.or(vp);
        }
    }

    /// Byte `k` of a home as a memory operand.
    fn hop(&self, h: Home, k: i32) -> Op {
        match h {
            Home::Static(o) => Op::Mem(Imm::sym(&self.fsym, o + k)),
            Home::Ix(d) => Op::Idx(R16::IX, (d as i32 + k) as i16),
        }
    }

    fn himm(&self, h: Home, k: i32) -> Imm {
        match h {
            Home::Static(o) => Imm::sym(&self.fsym, o + k),
            Home::Ix(_) => unreachable!(),
        }
    }

    fn var_loc(&mut self, v: Value) -> VarLoc {
        match self.rm(v).cloned() {
            Some(Remat::Num(x)) => return VarLoc::Const(x as i64),
            Some(Remat::Sym(i)) => return VarLoc::Addr(i),
            Some(Remat::Frame(_) | Remat::Byte { .. } | Remat::Iy(_)) => return VarLoc::Undef,
            None => {}
        }
        if self.dirty(v) {
            if self.find16(v).is_none() && self.find8(v, 0, None).is_none() {
                // Only in the flags (a compare feeding a branch).
                return VarLoc::Undef;
            }
            self.spill(v);
        }
        match self.home[v.0 as usize] {
            Some(Home::Static(o)) => VarLoc::Static(Imm::sym(&self.fsym, o)),
            Some(Home::Ix(d)) => VarLoc::Frame(d),
            None => VarLoc::Undef,
        }
    }

    // ------------------------------------------------------------ cache

    fn holds(&self, x: R8, v: Value, k: u8) -> bool {
        self.regs[x.idx()] == Reg::Byte(v, k)
    }

    fn pair_holds(&self, p: R16, v: Value) -> bool {
        let (h, l) = p.halves();
        self.holds(h, v, 1) && self.holds(l, v, 0)
    }

    fn find16(&self, v: Value) -> Option<R16> {
        [HL, DE, BC].into_iter().find(|p| self.pair_holds(*p, v))
    }

    fn find8(&self, v: Value, k: u8, except: Option<R8>) -> Option<R8> {
        ALL8.into_iter().find(|x| Some(*x) != except && self.holds(*x, v, k))
    }

    fn is_locked(&self, x: R8) -> bool {
        self.locked >> x.idx() & 1 != 0
    }

    fn lock(&mut self, x: R8) {
        self.locked |= 1 << x.idx();
    }

    fn lock16(&mut self, p: R16) {
        let (h, l) = p.halves();
        self.lock(h);
        self.lock(l);
    }

    fn unlock(&mut self, x: R8) {
        self.locked &= !(1 << x.idx());
    }

    fn set(&mut self, x: R8, c: Reg) {
        self.regs[x.idx()] = c;
    }

    fn set16(&mut self, p: R16, v: Value) {
        let (h, l) = p.halves();
        self.set(h, Reg::Byte(v, 1));
        self.set(l, Reg::Byte(v, 0));
    }

    /// About to write `x` as part of a result: the instruction's operands
    /// are no longer needed beyond their remaining uses.
    fn overwrite(&mut self, x: R8) {
        self.pins.clear();
        self.drop_reg(x);
    }

    /// About to write `x`: keep a needed dirty value it holds.
    fn drop_reg(&mut self, x: R8) {
        self.touched |= 1 << x.idx();
        self.note_clobber(1 << x.idx());
        if let Reg::Byte(v, _) = self.regs[x.idx()]
            && !self.raw
            && self.dirty(v)
            && self.live(v)
            && !self.saved_free.contains(&v)
            && self.walk_skip != Some(v)
        {
            let need = match self.w(v) {
                1 if self.s2() => self.find8(v, 0, Some(x)).is_none(),
                1 => x == A || !self.holds(A, v, 0) && self.find8(v, 0, Some(x)).is_none(),
                _ => [HL, DE, BC].into_iter().filter(|p| self.pair_holds(*p, v)).all(|p| pair_of(x) == Some(p)),
            };
            if need && !(self.s2() && self.rescue(x, v)) {
                self.spill(v);
            }
        }
        self.regs[x.idx()] = Reg::Empty;
    }

    /// Stage-2 feedback: registers `mask` are written now; charge every
    /// class live here.
    fn note_clobber(&mut self, mask: u8) {
        if self.in_term || !self.track || !self.s2() {
            return;
        }
        // Live after this instruction (its operands that die here do not
        // count): a write costs a class one spill and one reload per block.
        let wt = self.bw.get(self.cur_block.0 as usize).copied().unwrap_or(1).min(u32::MAX as u64) as u32;
        let live: Vec<Value> = self
            .avail
            .iter()
            .filter(|v| self.rm(*v).is_none() && (self.remaining[v.0 as usize] > 0 || self.live_out_cur.has(*v)))
            .collect();
        for v in live {
            let c = self.class[v.0 as usize];
            for k in 0..7u8 {
                if mask >> k & 1 != 0 && !self.charged.contains(&(c, k)) {
                    self.charged.push((c, k));
                    self.pen[c as usize][k as usize] = self.pen[c as usize][k as usize].saturating_add(wt);
                }
            }
        }
    }

    /// Stage 2: an empty register (one holding any value may be the
    /// source of the instruction being emitted).
    fn spare(&self, y: R8) -> bool {
        // (A register holding a dead value is as good as an empty one, as
        // in `spare_pair`; M7. Not in a terminator: its arguments no
        // longer count as uses while the edge moves place them; nor an
        // operand of the instruction being lowered, which may still be
        // read after its result's register is written: a store's value.)
        !self.is_locked(y)
            && self.touched >> y.idx() & 1 == 0
            && match self.regs[y.idx()] {
                Reg::Empty => true,
                Reg::Byte(w, _) => self.o.dead_regs && !self.in_term && !self.live(w) && !self.inst_uses.contains(&w),
            }
    }

    /// Stage 2: keep the only copy of `v` (in `x`, about to be
    /// overwritten) by moving it to a spare register instead of writing
    /// it to memory.
    fn rescue(&mut self, x: R8, v: Value) -> bool {
        // Not a value only later blocks use that has no register there:
        // it goes to its home anyway, the copy would be wasted (M7).
        if self.o.next_use
            && self.s2()
            && !self.in_term
            && !self.inst_uses.contains(&v)
            && self.next_use(v) == 1000
            && self.bloc[self.class[v.0 as usize] as usize].is_none()
        {
            return false;
        }
        match self.w(v) {
            1 if self.holds(x, v, 0) => {
                let Some(y) = [B, C, D, E, H, L].into_iter().find(|y| *y != x && self.spare(*y)) else { return false };
                self.e(Mn::Ld, vec![r(y), r(x)]);
                self.regs[y.idx()] = Reg::Byte(v, 0);
                true
            }
            2 => {
                let Some(p) = pair_of(x).filter(|p| self.pair_holds(*p, v)) else { return false };
                let Some(q) = [DE, BC, HL].into_iter().find(|q| {
                    let (h, l) = q.halves();
                    *q != p && self.spare(h) && self.spare(l)
                }) else {
                    return false;
                };
                // A copy (not ex de,hl): the instruction being emitted may
                // still read `x` in place.
                let (ph, pl) = p.halves();
                let (qh, ql) = q.halves();
                self.e(Mn::Ld, vec![r(qh), r(ph)]);
                self.e(Mn::Ld, vec![r(ql), r(pl)]);
                self.set16(q, v);
                true
            }
            _ => false,
        }
    }

    fn clobber(&mut self, x: R8) {
        if self.is_locked(x) {
            self.internal(format!("register {} is in use", x.name()));
        }
        self.drop_reg(x);
    }

    fn clobber16(&mut self, p: R16) {
        let (h, l) = p.halves();
        self.clobber(h);
        self.clobber(l);
    }

    fn overwrite16(&mut self, p: R16) {
        let (h, l) = p.halves();
        self.overwrite(h);
        self.overwrite(l);
    }

    fn drop16(&mut self, p: R16) {
        let (h, l) = p.halves();
        self.drop_reg(h);
        self.drop_reg(l);
    }

    /// Forget registers (no write-back): after calls.
    fn forget(&mut self, set: RegSet) {
        for x in ALL8 {
            if set.contains_item(x.name()) {
                self.touched |= 1 << x.idx();
                self.note_clobber(1 << x.idx());
                self.regs[x.idx()] = Reg::Empty;
            }
        }
    }

    /// Write a dirty value to its home.
    fn spill(&mut self, v: Value) {
        let h = self.home_of(v);
        match self.w(v) {
            1 => {
                if self.holds(A, v, 0) {
                    let o = self.hop(h, 0);
                    self.e(Mn::Ld, vec![o, r(A)]);
                } else if let Some(x) = self.find8(v, 0, None) {
                    if self.ix {
                        let o = self.hop(h, 0);
                        self.e(Mn::Ld, vec![o, r(x)]);
                    } else if self.s2() && (self.is_locked(A) || self.regs[A.idx()] != Reg::Empty) {
                        // Through A, keeping A (and the flags): stage 2
                        // has bytes in other registers that A's content
                        // must not be written back for.
                        self.e(Mn::Push, vec![rr(R16::AF)]);
                        self.e(Mn::Ld, vec![r(A), r(x)]);
                        let o = self.hop(h, 0);
                        self.e(Mn::Ld, vec![o, r(A)]);
                        self.e(Mn::Pop, vec![rr(R16::AF)]);
                    } else {
                        if self.is_locked(A) {
                            self.internal("no register to write back a byte".into());
                        }
                        // A's own dirty content goes first (`v` counts as
                        // written meanwhile, so it is not written back from
                        // A; the debugger sees it in memory only once it
                        // is).
                        let c = self.class[v.0 as usize] as usize;
                        let was = (self.in_home[v.0 as usize], self.home_val[c]);
                        self.mark_home(v);
                        self.drop_reg(A);
                        self.in_home[v.0 as usize] = was.0;
                        self.home_val[c] = was.1;
                        self.e(Mn::Ld, vec![r(A), r(x)]);
                        self.set(A, Reg::Byte(v, 0));
                        let o = self.hop(h, 0);
                        self.e(Mn::Ld, vec![o, r(A)]);
                    }
                } else {
                    self.internal(format!("value %{} is lost", v.0));
                }
            }
            2 => match self.find16(v) {
                Some(p) => self.store_pair_raw(p, h, 0),
                None => self.internal(format!("value %{} is lost", v.0)),
            },
            _ => self.internal(format!("spill of a {}-byte value", self.w(v))),
        }
        self.mark_home(v);
    }

    /// Store a pair at home byte `k` (no cache change).
    fn store_pair_raw(&mut self, p: R16, h: Home, k: i32) {
        match h {
            Home::Static(_) => {
                let o = self.hop(h, k);
                self.e(Mn::Ld, vec![o, rr(p)]);
            }
            Home::Ix(_) => {
                let (hi, lo) = p.halves();
                if k >= 0 {
                    let o = self.hop(h, k);
                    self.e(Mn::Ld, vec![o, r(lo)]);
                }
                let o = self.hop(h, k + 1);
                self.e(Mn::Ld, vec![o, r(hi)]);
            }
        }
    }

    /// Write back every dirty value still needed (or all, `all`).
    fn spill_live(&mut self, keep_flags: bool) {
        let _ = keep_flags;
        for x in ALL8 {
            if let Reg::Byte(v, _) = self.regs[x.idx()]
                && self.dirty(v)
                && self.live(v)
            {
                self.spill(v);
            }
        }
    }

    /// Write back dirty values in these registers that are still needed
    /// (not those pushed across the call being lowered).
    fn spill_regs(&mut self, set: RegSet) {
        for x in ALL8 {
            if !set.contains_item(x.name()) {
                continue;
            }
            if let Reg::Byte(v, _) = self.regs[x.idx()]
                && self.dirty(v)
                && self.live(v)
                && !self.saved.contains(&v)
                && !(self.call_save() && self.kept_outside(v, set))
            {
                self.spill(v);
            }
        }
    }

    /// `call-save`: `v` is whole in registers outside `set` too (it
    /// survives what changes `set`).
    fn kept_outside(&self, v: Value, set: RegSet) -> bool {
        let out = |x: R8| !set.contains_item(x.name());
        match self.w(v) {
            1 => ALL8.into_iter().any(|y| out(y) && self.holds(y, v, 0)),
            2 => [HL, DE, BC].into_iter().any(|q| {
                let (qh, ql) = q.halves();
                out(qh) && out(ql) && self.pair_holds(q, v)
            }),
            _ => false,
        }
    }

    // ------------------------------------------------------------ loads

    /// Load byte `k` of `v` into `x`.
    fn load_byte(&mut self, x: R8, v: Value, k: u8) {
        if self.holds(x, v, k) {
            return;
        }
        if let Some(s) = self.find8(v, k, Some(x)) {
            self.clobber(x);
            self.e(Mn::Ld, vec![r(x), r(s)]);
            self.set(x, Reg::Byte(v, k));
            return;
        }
        match self.rm(v).cloned() {
            Some(Remat::Num(c)) => {
                self.clobber(x);
                self.e(Mn::Ld, vec![r(x), n((c >> (8 * k)) as i64 & 0xFF)]);
                self.set(x, Reg::Byte(v, k));
                return;
            }
            Some(Remat::Byte { src, k: sk, high }) => {
                if (k == 1) == high {
                    self.load_byte(x, src, sk);
                } else {
                    self.clobber(x);
                    self.e(Mn::Ld, vec![r(x), n(0)]);
                }
                self.set(x, Reg::Byte(v, k));
                return;
            }
            Some(_) => {
                // An address: build it in HL (or the pair of x) first.
                let p = match pair_of(x) {
                    Some(p) if !self.is_locked(p.halves().0) && !self.is_locked(p.halves().1) => p,
                    _ => HL,
                };
                self.load16(p, v);
                let (hi, lo) = p.halves();
                let s = if k == 0 { lo } else { hi };
                if s != x {
                    self.lock16(p);
                    self.clobber(x);
                    self.e(Mn::Ld, vec![r(x), r(s)]);
                    self.set(x, Reg::Byte(v, k));
                    self.unlock(hi);
                    self.unlock(lo);
                }
                return;
            }
            None => {}
        }
        let Some(h) = self.home[v.0 as usize].filter(|_| self.in_home[v.0 as usize]) else {
            self.internal(format!("value %{} has no location (byte {k})", v.0));
            return;
        };
        if self.ix || x == A {
            self.clobber(x);
            let o = self.hop(h, k as i32);
            self.e(Mn::Ld, vec![r(x), o]);
            self.set(x, Reg::Byte(v, k));
            return;
        }
        let p = pair_of(x).unwrap();
        let (hi, lo) = p.halves();
        let partner = if x == hi { lo } else { hi };
        let use_pair = !self.is_locked(partner) && (p == HL || self.is_locked(A));
        if use_pair {
            self.clobber(x);
            self.clobber(partner);
            let base = k as i32 - if x == hi { 1 } else { 0 };
            let o = self.hop(h, base);
            self.e(Mn::Ld, vec![rr(p), o]);
            self.set(x, Reg::Byte(v, k));
            let w = self.w(v) as i32;
            let pk = if x == hi { k as i32 - 1 } else { k as i32 + 1 };
            if (0..w).contains(&pk) && w <= 2 {
                self.set(partner, Reg::Byte(v, pk as u8));
            }
        } else if self.is_locked(A) {
            // A and x's partner are taken (a call's arguments: one in A
            // already in place, the other half of x's pair placed; M8.1,
            // Glimmerwood 2's `kit_bg_set_attr(pal_table[..], col, row)`).
            // Through HL if it is free, else A kept on the stack.
            // Only on the first attempt: the register search's later
            // attempts give up here as they did before M8.1, so every
            // program that built before builds byte for byte the same
            // (Glimmerwood 2's light_update would otherwise win 22 bytes
            // from a search attempt that used to fail).
            // (M9, `search-args` in `--next`: the later attempts too.)
            if self.searching && !self.o.next.search_args {
                self.internal("register a is in use".into());
                return;
            }
            let o = self.hop(h, k as i32);
            if !self.is_locked(H) && !self.is_locked(L) && x != H && x != L {
                self.clobber(H);
                self.clobber(L);
                self.e(Mn::Ld, vec![rr(HL), o]);
                self.set(L, Reg::Byte(v, k));
                if (k as u32 + 1) < self.w(v) as u32 && self.w(v) <= 2 {
                    self.set(H, Reg::Byte(v, k + 1));
                }
                self.clobber(x);
                self.e(Mn::Ld, vec![r(x), r(L)]);
            } else {
                self.clobber(x);
                self.e(Mn::Push, vec![rr(R16::AF)]);
                self.e(Mn::Ld, vec![r(A), o]);
                self.e(Mn::Ld, vec![r(x), r(A)]);
                self.e(Mn::Pop, vec![rr(R16::AF)]);
            }
            self.set(x, Reg::Byte(v, k));
        } else {
            self.clobber(A);
            let o = self.hop(h, k as i32);
            self.e(Mn::Ld, vec![r(A), o]);
            self.set(A, Reg::Byte(v, k));
            self.clobber(x);
            self.e(Mn::Ld, vec![r(x), r(A)]);
            self.set(x, Reg::Byte(v, k));
        }
    }

    fn load8(&mut self, x: R8, v: Value) {
        self.load_byte(x, v, 0);
    }

    /// Load a 16-bit value into a pair.
    fn load16(&mut self, p: R16, v: Value) {
        if self.pair_holds(p, v) {
            return;
        }
        let (ph, pl) = p.halves();
        if let Some(q) = self.find16(v) {
            // (Not when it would move a live value into registers a
            // contract call is about to change.)
            let (qh, ql) = q.halves();
            let doomed = (self.doomed >> qh.idx() | self.doomed >> ql.idx()) & 1 != 0;
            let keeps = [ph, pl].iter().any(|x| matches!(self.regs[x.idx()], Reg::Byte(w, _) if self.dirty(w) && self.live(w)));
            let swap = matches!((p, q), (HL, DE) | (DE, HL)) && [D, E, H, L].iter().all(|x| !self.is_locked(*x)) && !(doomed && keeps);
            if swap {
                self.e(Mn::Ex, vec![rr(DE), rr(HL)]);
                self.regs.swap(D.idx(), H.idx());
                self.regs.swap(E.idx(), L.idx());
                return;
            }
            self.clobber16(p);
            self.e(Mn::Ld, vec![r(ph), r(qh)]);
            self.e(Mn::Ld, vec![r(pl), r(ql)]);
            self.set16(p, v);
            return;
        }
        match self.rm(v).cloned() {
            Some(Remat::Num(c)) => {
                self.clobber16(p);
                self.e(Mn::Ld, vec![rr(p), n((c & 0xFFFF) as i64)]);
                self.set16(p, v);
                return;
            }
            Some(Remat::Sym(i)) => {
                self.clobber16(p);
                self.e(Mn::Ld, vec![rr(p), Op::Imm(i)]);
                self.set16(p, v);
                return;
            }
            Some(Remat::Frame(d)) => {
                // IX + d = SP + reserved + pushed + d.
                if p != HL {
                    self.load16(HL, v);
                    self.lock16(HL);
                    self.clobber16(p);
                    self.e(Mn::Ld, vec![r(ph), r(H)]);
                    self.e(Mn::Ld, vec![r(pl), r(L)]);
                    self.set16(p, v);
                    self.unlock(H);
                    self.unlock(L);
                    return;
                }
                self.clobber16(HL);
                let off = self.sp_off as i32 + d;
                self.e(Mn::Ld, vec![rr(HL), Op::Imm(Imm::sym(&self.fsym, off))]);
                self.e(Mn::Add, vec![rr(HL), rr(R16::SP)]);
                self.set16(HL, v);
                return;
            }
            Some(Remat::Iy(d)) => {
                if d != 0 {
                    self.internal(format!("value %{} (IY{d:+}) wanted in a register", v.0));
                }
                self.clobber16(p);
                self.e(Mn::Push, vec![rr(R16::IY)]);
                self.e(Mn::Pop, vec![rr(p)]);
                self.set16(p, v);
                return;
            }
            Some(Remat::Byte { src, k, high }) => {
                let (ph, pl) = p.halves();
                let (dst, zero) = if high { (ph, pl) } else { (pl, ph) };
                self.load_byte(dst, src, k);
                self.lock(dst);
                self.clobber(zero);
                self.e(Mn::Ld, vec![r(zero), n(0)]);
                self.unlock(dst);
                self.set16(p, v);
                return;
            }
            None => {}
        }
        // Bytes in single registers (e.g. after a byte load): rebuild.
        let Some(h) = self.home[v.0 as usize].filter(|_| self.in_home[v.0 as usize]) else {
            self.internal(format!("value %{} has no location", v.0));
            return;
        };
        self.clobber16(p);
        match h {
            Home::Static(_) => {
                let o = self.hop(h, 0);
                self.e(Mn::Ld, vec![rr(p), o]);
            }
            Home::Ix(_) => {
                let o = self.hop(h, 0);
                self.e(Mn::Ld, vec![r(pl), o]);
                let o = self.hop(h, 1);
                self.e(Mn::Ld, vec![r(ph), o]);
            }
        }
        self.set16(p, v);
    }

    /// Load a 1- or 2-byte operand zero- or sign-extended into a pair.
    fn load_ext16(&mut self, p: R16, v: Value, signed: bool) {
        if self.w(v) == 2 {
            self.load16(p, v);
            return;
        }
        let (ph, pl) = p.halves();
        if signed {
            self.load8(A, v);
            self.lock(A);
            self.clobber16(p);
            self.unlock(A);
            self.e(Mn::Ld, vec![r(pl), r(A)]);
            self.drop_reg(A);
            self.e(Mn::Rla, vec![]);
            self.e(Mn::Sbc, vec![r(A), r(A)]);
            self.e(Mn::Ld, vec![r(ph), r(A)]);
        } else {
            self.load8(pl, v);
            self.drop_reg(pl);
            self.clobber(ph);
            self.e(Mn::Ld, vec![r(ph), n(0)]);
        }
        self.regs[ph.idx()] = Reg::Empty;
        self.regs[pl.idx()] = Reg::Empty;
    }

    /// Word `k` (0 low, 1 high) of a 32-bit operand into a pair (no cache
    /// entry).
    fn load_word(&mut self, p: R16, v: Opnd, k: u8) {
        self.clobber16(p);
        match v {
            Opnd::N(c) => self.e(Mn::Ld, vec![rr(p), n((c >> (16 * k)) as i64 & 0xFFFF)]),
            Opnd::V(v) => {
                let Some(h) = self.home[v.0 as usize] else {
                    self.internal(format!("32-bit value %{} has no home", v.0));
                    return;
                };
                match h {
                    Home::Static(_) => {
                        let o = self.hop(h, 2 * k as i32);
                        self.e(Mn::Ld, vec![rr(p), o]);
                    }
                    Home::Ix(_) => {
                        let (ph, pl) = p.halves();
                        let o = self.hop(h, 2 * k as i32);
                        self.e(Mn::Ld, vec![r(pl), o]);
                        let o = self.hop(h, 2 * k as i32 + 1);
                        self.e(Mn::Ld, vec![r(ph), o]);
                    }
                }
            }
        }
    }

    fn store_word(&mut self, p: R16, v: Value, k: u8) {
        let h = self.home_of(v);
        self.store_pair_raw(p, h, 2 * k as i32);
    }

    /// Byte `k` of a 32-bit (or any in-memory) operand into A.
    fn load_a_byte(&mut self, v: Opnd, k: u8) {
        self.clobber(A);
        match v {
            Opnd::N(c) => self.e(Mn::Ld, vec![r(A), n((c >> (8 * k)) as i64 & 0xFF)]),
            Opnd::V(v) => {
                let h = self.home[v.0 as usize].unwrap_or(Home::Static(0));
                let o = self.hop(h, k as i32);
                self.e(Mn::Ld, vec![r(A), o]);
            }
        }
    }

    fn store_a_byte(&mut self, v: Value, k: u8) {
        let h = self.home_of(v);
        let o = self.hop(h, k as i32);
        self.e(Mn::Ld, vec![o, r(A)]);
    }

    /// An 8-bit operand for an ALU instruction with A (byte `k` of `v`),
    /// keeping A free. Locks the register used.
    fn alu_src(&mut self, v: Value, k: u8) -> Src {
        if let Some(c) = self.num(v) {
            return Src::Imm((c >> (8 * k)) as u8);
        }
        if let Some(x) = self.find8(v, k, Some(A)) {
            self.lock(x);
            return Src::Reg(x);
        }
        if self.rm(v).is_none()
            && self.in_home[v.0 as usize]
            && let Some(Home::Ix(d)) = self.home[v.0 as usize]
        {
            return Src::Idx(d + k as i16);
        }
        let x = self.free8(&[B, C, D, E, L, H]);
        self.load_byte(x, v, k);
        self.lock(x);
        Src::Reg(x)
    }

    /// A register to use as scratch: empty, dead or clean first.
    fn free8(&self, cands: &[R8]) -> R8 {
        let mut best = None;
        let mut score = (99, 0);
        for &x in cands {
            if self.is_locked(x) {
                continue;
            }
            let s = match self.regs[x.idx()] {
                Reg::Empty => 0,
                Reg::Byte(v, _) if !self.live(v) => 1,
                Reg::Byte(v, _) if !self.dirty(v) => 2,
                _ => 3,
            };
            // Among live values, the one needed last goes (Belady; M7).
            let far = match self.regs[x.idx()] {
                Reg::Byte(v, _) if s >= 2 && self.o.next_use && !self.o.debug => usize::MAX - self.next_use(v),
                _ => 0,
            };
            let s = (s, far);
            if s < score {
                score = s;
                best = Some(x);
            }
        }
        best.unwrap_or(B)
    }

    // ------------------------------------------------------------ results

    fn def8(&mut self, v: Value, x: R8) {
        self.set(x, Reg::Byte(v, 0));
        self.in_home[v.0 as usize] = false;
        if x != A {
            self.clobber(A);
            self.e(Mn::Ld, vec![r(A), r(x)]);
            self.set(A, Reg::Byte(v, 0));
        }
    }

    /// `v` is now in `x` only (no copy in A).
    fn def8_in(&mut self, v: Value, x: R8) {
        self.set(x, Reg::Byte(v, 0));
        self.in_home[v.0 as usize] = false;
    }

    /// `loop-iy`: the latch's `p + step` as IY += step (the old pointer
    /// is not used after it: `iyloop::find`).
    fn iy_step(&mut self, step: i32) {
        if step.unsigned_abs() <= 4 {
            let mn = if step > 0 { Mn::Inc } else { Mn::Dec };
            for _ in 0..step.unsigned_abs() {
                self.e(mn, vec![rr(R16::IY)]);
            }
            return;
        }
        // A pair holding nothing still needed, else DE (or BC) given up.
        let free = |g: &Self, q: R16| {
            let (h, l) = q.halves();
            [h, l].iter().all(|x| !g.is_locked(*x) && matches!(g.regs[x.idx()], Reg::Empty) || matches!(g.regs[x.idx()], Reg::Byte(w, _) if !g.live(w) && !g.is_locked(*x)))
        };
        let q = if free(self, DE) {
            DE
        } else if free(self, BC) {
            BC
        } else if !self.is_locked(D) && !self.is_locked(E) {
            DE
        } else {
            BC
        };
        self.clobber16(q);
        self.e(Mn::Ld, vec![rr(q), n((step & 0xFFFF) as i64)]);
        self.e(Mn::Add, vec![rr(R16::IY), rr(q)]);
        self.forget(RegSet::parse(if q == DE { "DE" } else { "BC" }).unwrap());
    }

    /// `loop-iy`: the argument for the IY loop pointer on an edge into
    /// its loop from outside (a constant address), if `t` is one.
    fn iy_entry_arg(&self, t: &Target) -> Option<Value> {
        let y = self.iy.iter().find(|y| y.header == t.block)?;
        let k = self.f.block(t.block).params.iter().position(|p| *p == y.p)?;
        let a = t.args[k];
        (a != y.next && a != y.p).then_some(a)
    }

    /// `loop-iy`: IY = the loop pointer's start on an edge into the loop.
    fn iy_enter(&mut self, t: &Target) {
        let Some(a) = self.iy_entry_arg(t) else { return };
        match self.rm(a).cloned() {
            Some(Remat::Num(c)) => self.e(Mn::Ld, vec![rr(R16::IY), n((c & 0xFFFF) as i64)]),
            Some(Remat::Sym(i)) => self.e(Mn::Ld, vec![rr(R16::IY), Op::Imm(i)]),
            _ => self.internal(format!("loop pointer start %{} not a constant", a.0)),
        }
    }

    fn def16(&mut self, v: Value, p: R16) {
        self.set16(p, v);
        self.in_home[v.0 as usize] = false;
    }

    // ------------------------------------------------------------ instructions

    fn inst(&mut self, res: Option<Value>, op: &IOp) {
        match op {
            IOp::Stmt => {
                // Bindings of a statement without code take effect where
                // the next one starts.
                for (var, b) in std::mem::take(&mut self.deferred) {
                    self.bound.retain(|(v, _)| *v != var);
                    self.bound.push((var, b));
                }
                if self.o.debug {
                    self.spill_live(true);
                    self.regs = [Reg::Empty; 7];
                }
                if self.o.comments {
                    let file = self.m.files.get(self.loc.file as usize).map_or("?", |f| f.path.as_str());
                    let c = format!("{file}:{}", self.loc.line);
                    self.push_line(Item::Comment(c));
                }
                self.line_flags |= lf::STMT;
            }
            IOp::DbgDeclare(var, slot) => {
                let l = match self.slot_home.get(slot.0 as usize).copied().flatten() {
                    Some(Home::Static(o)) => VarLoc::Static(Imm::sym(&self.fsym, o)),
                    Some(Home::Ix(d)) => VarLoc::Frame(d),
                    None => VarLoc::Undef,
                };
                self.declares.push((var.0, l));
            }
            IOp::DbgValue(var, dv) if self.s2() => {
                let b = match dv {
                    DbgVal::Value(v) => Bind::V(*v),
                    DbgVal::Const(c) => Bind::K(*c),
                    DbgVal::Undef => Bind::Undef,
                };
                self.bind_var(var.0, b);
            }
            IOp::DbgValue(var, dv) => {
                let l = match dv {
                    DbgVal::Value(v) => self.var_loc(*v),
                    DbgVal::Const(c) => VarLoc::Const(*c),
                    DbgVal::Undef => VarLoc::Undef,
                };
                self.events.push(Event::Var { var: var.0, loc: l });
            }
            IOp::Const(_) | IOp::Addr(..) | IOp::SlotAddr(_) => {}
            IOp::Asm(text) => self.inline_asm(res, text),
            _ => {
                let Some(v) = res else {
                    self.side_effect(op);
                    return;
                };
                if self.fold_pending[v.0 as usize] {
                    return;
                }
                if let Some(y) = self.iy.iter().find(|y| y.next == v) {
                    let step = y.step;
                    self.iy_step(step);
                    return;
                }
                if self.rm(v).is_some() {
                    return;
                }
                self.value(v, op);
            }
        }
    }

    /// Inline assembler: every live value goes home first; afterwards no
    /// register or flag is known. A result comes from A / HL / DEHL.
    fn inline_asm(&mut self, res: Option<Value>, text: &str) {
        self.spill_live(false);
        self.regs = [Reg::Empty; 7];
        self.note_clobber(0x7F);
        self.flags = None;
        self.zf = None;
        for l in text.lines() {
            self.push_line(Item::Asm(l.to_string()));
        }
        if let Some(v) = res {
            match self.w(v) {
                1 => self.def8(v, A),
                2 => self.def16(v, HL),
                _ => {
                    self.store_word(HL, v, 0);
                    self.store_word(DE, v, 1);
                    self.mark_home(v);
                }
            }
        }
    }

    fn side_effect(&mut self, op: &IOp) {
        match op {
            IOp::Store(p, v, _) => self.store(*p, *v),
            IOp::Call(c, args) => self.call(None, c, args),
            IOp::Intrinsic(i, args) => self.intrinsic(None, *i, args),
            _ => {}
        }
    }

    fn value(&mut self, v: Value, op: &IOp) {
        match op {
            IOp::Bin(o, x, y) => self.bin(v, *o, *x, *y),
            IOp::PtrAdd(x, y) => self.bin(v, BinOp::Add, *x, *y),
            IOp::Un(o, x) => self.un(v, *o, *x),
            IOp::Cmp(o, x, y) => {
                let c = self.cmp(*o, *x, *y);
                self.finish_i1(v, c);
            }
            IOp::Cast(o, x) => self.cast(v, *o, *x),
            IOp::Select(c, a, b) => self.select(v, *c, *a, *b),
            IOp::Load(p, _) => self.load(v, *p),
            IOp::Call(c, args) => self.call(Some(v), c, args),
            IOp::Intrinsic(i, args) => self.intrinsic(Some(v), *i, args),
            IOp::Store(..) => {}
            _ => {}
        }
    }

    /// Can an i1 stay in the flags (only use: this block's branch, nothing
    /// that changes flags in between)?
    fn fusable(&self, v: Value) -> bool {
        // (Stage 2 counts uses per block: a value live out is needed
        // later too.)
        if self.remaining[v.0 as usize] != 1 || self.live_out_cur.has(v) {
            return false;
        }
        let blk = self.f.block(self.cur_block);
        let Term::CondBr(c, t, e) = &blk.term else { return false };
        if *c != v || t.args.contains(&v) || e.args.contains(&v) {
            return false;
        }
        blk.insts[self.cur_inst + 1..].iter().all(|i| {
            i.op.is_debug()
                || matches!(i.op, IOp::Const(_) | IOp::Addr(..) | IOp::SlotAddr(_))
                || i.res.is_some_and(|r| self.rm(r).is_some())
        })
    }

    /// An i1 result whose value is the condition `c` of the flags.
    fn finish_i1(&mut self, v: Value, c: Cc) {
        if self.fusable(v) {
            self.flags = Some((v, c));
            return;
        }
        self.materialize(v, c);
    }

    fn materialize(&mut self, v: Value, c: Cc) {
        // Write-backs (ld) keep the flags.
        self.overwrite(A);
        match c {
            Cc::C => {
                self.e(Mn::Ld, vec![r(A), n(0)]);
                self.e(Mn::Rla, vec![]);
            }
            Cc::Nc => {
                self.e(Mn::Sbc, vec![r(A), r(A)]);
                self.e(Mn::Inc, vec![r(A)]);
            }
            _ => {
                let l = self.new_label("c");
                self.e(Mn::Ld, vec![r(A), n(0)]);
                let mn = if c.inverse().jr_ok() { Mn::Jr } else { Mn::Jp };
                self.e(mn, vec![cc(c.inverse()), lab(&l)]);
                self.e(Mn::Inc, vec![r(A)]);
                self.label(&l);
            }
        }
        self.def8(v, A);
    }

    /// The condition for an i1 value: flags if they hold it, else test it.
    fn cond_of(&mut self, v: Value) -> Cc {
        if let Some((fv, c)) = self.flags
            && fv == v
        {
            return c;
        }
        if let Some(k) = self.num(v) {
            // Constant: make Z mean "true" or "false".
            self.overwrite(A);
            self.e(Mn::Xor, vec![r(A)]);
            return if k & 1 != 0 { Cc::Z } else { Cc::Nz };
        }
        // In a register: tested in place (`inc r / dec r` keeps A and
        // the value).
        if let Some(x) = self.find8(v, 0, None).filter(|x| *x != A) {
            self.e(Mn::Inc, vec![r(x)]);
            self.e(Mn::Dec, vec![r(x)]);
            return Cc::Nz;
        }
        self.load8(A, v);
        self.e(Mn::Or, vec![r(A)]);
        Cc::Nz
    }

    // ------------------------------------------------------------ arithmetic

    fn bin(&mut self, v: Value, o: BinOp, x: Value, y: Value) {
        if self.o.next.signed_half && o == BinOp::SDiv && self.num(y) == Some(2) && matches!(self.w(v), 1 | 2) {
            self.signed_half(v, x);
            return;
        }
        match self.w(v) {
            1 => self.bin8(v, o, x, y),
            2 => self.bin16(v, o, x, y),
            4 => self.bin32(v, o, x, y),
            _ => {}
        }
    }

    /// SRA rounds down. Biasing negative dividends by one first gives signed
    /// division's truncation toward zero, including the most negative input.
    fn signed_half(&mut self, v: Value, x: Value) {
        let pair = if self.w(v) == 2 { Some(self.target16(v, x)) } else { None };
        let (high, operand) = if let Some(p) = pair {
            self.load16(p, x);
            self.lock16(p);
            self.overwrite16(p);
            (p.halves().0, rr(p))
        } else {
            let q = self.target8(v, x);
            self.load8(q, x);
            self.overwrite(q);
            (q, r(q))
        };
        let shift = self.new_label("half");
        self.e(Mn::Bit, vec![n(7), r(high)]);
        self.e(Mn::Jr, vec![cc(Cc::Z), lab(&shift)]);
        self.e(Mn::Inc, vec![operand]);
        self.label(&shift);
        self.e(Mn::Sra, vec![r(high)]);
        if let Some(p) = pair {
            self.e(Mn::Rr, vec![r(p.halves().1)]);
            self.def16(v, p);
        } else {
            self.def8_in(v, high);
        }
    }

    /// Stage 2: the pair in which to compute `v` from `x` in place: where
    /// `x` is when it dies here, else where `v` goes between blocks (a
    /// pair), else HL.
    fn target16(&mut self, v: Value, x: Value) -> R16 {
        if !self.s2() || self.o.debug {
            return HL;
        }
        let want = match self.bloc[self.class[v.0 as usize] as usize] {
            Some(Place::R16(p)) if self.rm(v).is_none() && self.locked & (1 << p.halves().0.idx() | 1 << p.halves().1.idx()) == 0 => {
                Some(p)
            }
            _ => None,
        };
        if self.dies(x) && self.w(x) == 2 {
            if let Some(p) = want
                && self.pair_holds(p, x)
            {
                return p;
            }
            if let Some(p) = self.find16(x) {
                return p;
            }
        }
        want.or_else(|| self.spare_pair()).unwrap_or(HL)
    }

    /// Instructions until `v`'s next use in this block (the terminator
    /// counts as after the last instruction; only later blocks: 1000).
    fn next_use(&self, v: Value) -> usize {
        let blk = self.f.block(self.cur_block);
        // (A lazy byte, `Remat::Byte`, reads its source where it is used.)
        let reads = |u: &Value| *u == v || matches!(self.remat[u.0 as usize], Some(Remat::Byte { src, .. }) if src == v);
        let mut n = 0;
        for i in blk.insts.iter().skip(self.cur_inst + 1).filter(|i| !i.op.is_debug()) {
            if i.op.uses().iter().any(reads) {
                return n;
            }
            n += 1;
        }
        if blk.term.uses().iter().any(reads) { n } else { 1000 }
    }

    /// Stage 2, for a byte access through a pointer when no pair is spare
    /// (M7): DE or BC when what they hold is needed later than what HL
    /// holds (HL is then not emptied and refilled around the access).
    fn byte_access_pair(&self) -> Option<R16> {
        if !self.s2() || !self.o.next_use || self.in_term {
            return None;
        }
        let soonest = |p: R16| -> Option<usize> {
            let (h, l) = p.halves();
            if self.is_locked(h) || self.is_locked(l) {
                return None;
            }
            Some(
                [h, l]
                    .iter()
                    .filter_map(|x| match self.regs[x.idx()] {
                        Reg::Byte(w, _) if self.live(w) => Some(self.next_use(w)),
                        _ => None,
                    })
                    .min()
                    .unwrap_or(usize::MAX),
            )
        };
        let hl = soonest(HL)?;
        [DE, BC].into_iter().filter_map(|p| soonest(p).map(|d| (d, p))).filter(|(d, _)| *d > hl).max_by_key(|(d, _)| *d).map(|x| x.1)
    }

    /// Stage 2: a pair holding nothing still needed (HL first), so a
    /// value computed in place need not push a live one out of HL.
    fn spare_pair(&self) -> Option<R16> {
        if !self.s2() {
            return None;
        }
        [HL, DE, BC].into_iter().find(|p| {
            let (h, l) = p.halves();
            [h, l].iter().all(|x| {
                !self.is_locked(*x)
                    && match self.regs[x.idx()] {
                        Reg::Byte(w, _) => !self.live(w),
                        _ => true,
                    }
            })
        })
    }

    /// Stage 2: the register in which to change byte `x` in place (an
    /// increment, a shift), or A.
    fn target8(&mut self, v: Value, x: Value) -> R8 {
        if !self.s2() || self.o.debug {
            return A;
        }
        if let Some(q) = self.find8(x, 0, None).filter(|_| self.dies(x) && self.w(x) == 1) {
            return q;
        }
        match self.bloc[self.class[v.0 as usize] as usize] {
            Some(Place::R8(q)) if self.rm(v).is_none() && self.locked & (1 << q.idx()) == 0 => q,
            _ => A,
        }
    }

    /// Register allocation round 1 (`fold-load`): byte loads left to their
    /// one use, an 8-bit `add`/`sub`/`and`/`or`/`xor` later in the same
    /// block, with only loads and instructions without code in between
    /// (no store, call, arithmetic, inline assembler, volatile load or IY
    /// step) and no variable bound to the byte. The ALU instruction reads it from
    /// memory (`fold_alu`): `ld a,(de) / and (hl)` for `ld a,(hl) / ld b,a
    /// / ld a,(de) / ld c,a / ld a,b / and c`.
    fn plan_folds(&mut self) {
        let f = self.f;
        let mut uses = vec![0u32; f.vtypes.len()];
        for b in &f.blocks {
            for i in &b.insts {
                for u in i.op.uses() {
                    uses[u.0 as usize] += 1;
                }
            }
            for u in b.term.uses() {
                uses[u.0 as usize] += 1;
            }
        }
        // Block parameters and branch arguments share their coalescing
        // class's home and register: the pointer, read later than the IR
        // says, must not outlive the IR across a definition of such a
        // value (a class member: `p + 2` passed back as the next `p`).
        let mut phi = vec![false; f.vtypes.len()];
        for b in &f.blocks {
            for p in &b.params {
                phi[p.0 as usize] = true;
            }
            for t in b.term.targets() {
                for a in &t.args {
                    phi[a.0 as usize] = true;
                }
            }
        }
        for b in &f.blocks {
            for (k, i) in b.insts.iter().enumerate() {
                let (Some(v), IOp::Load(p, false)) = (i.res, &i.op) else { continue };
                if f.ty(v) != Ty::I8 || uses[v.0 as usize] != 1 {
                    continue;
                }
                let Some(j) = (k + 1..b.insts.len()).find(|&j| b.insts[j].op.uses().contains(&v)) else { continue };
                let (Some(cv), IOp::Bin(o, x, y)) = (b.insts[j].res, &b.insts[j].op) else { continue };
                if !matches!(o, BinOp::Add | BinOp::Sub | BinOp::And | BinOp::Or | BinOp::Xor) || x == y || f.ty(cv) != Ty::I8 || self.rm(cv).is_some() {
                    continue;
                }
                let other = if *y == v {
                    *x
                } else if o.commutative() {
                    *y
                } else {
                    continue;
                };
                if self.num(other).is_some() || matches!(self.addr_mode(*p), AddrMode::Abs(_)) {
                    continue;
                }
                // (Only loads and code-free instructions between: other
                // work there would need registers while the pointer is
                // held for the ALU instruction, and spill it: Saltglass.)
                let pure = b.insts[k + 1..j].iter().all(|m| match &m.op {
                    IOp::Load(_, vol) => !vol,
                    IOp::Const(_) | IOp::Addr(..) | IOp::SlotAddr(_) | IOp::DbgValue(..) | IOp::DbgDeclare(..) | IOp::Stmt => true,
                    _ => false,
                });
                let crosses = phi[p.0 as usize] && b.insts[k + 1..j].iter().any(|m| m.res.is_some_and(|r| phi[r.0 as usize]));
                if pure && !crosses {
                    self.fold[v.0 as usize] = Some(*p);
                    self.fold_pending[v.0 as usize] = true;
                }
            }
        }
    }

    /// `fold-load`: load a folded byte now (into A), where its one use
    /// cannot read it from memory.
    fn materialise(&mut self, v: Value) {
        if self.fold_pending[v.0 as usize]
            && let Some(p) = self.fold[v.0 as usize]
        {
            self.fold_pending[v.0 as usize] = false;
            // (`load` leaves its pointer's pair locked, or unlocks
            // everything: the caller's locks stand)
            let held = self.locked;
            self.load(v, p);
            self.locked = held;
        }
    }

    /// `fold-load`: `v = x op y` with a folded byte as the memory operand
    /// (`(hl)`, `(ix+d)`, `(iy+d)`) and the other in A; false (nothing
    /// emitted) where that does not apply.
    fn fold_alu(&mut self, v: Value, o: BinOp, x: Value, y: Value) -> bool {
        let mn = match o {
            BinOp::Add => Mn::Add,
            BinOp::Sub => Mn::Sub,
            BinOp::And => Mn::And,
            BinOp::Or => Mn::Or,
            BinOp::Xor => Mn::Xor,
            _ => return false,
        };
        if x == y {
            return false;
        }
        let pend = |g: &Self, u: Value| g.fold_pending[u.0 as usize];
        let ready = |g: &Self, u: Value| {
            let p = g.fold[u.0 as usize].unwrap();
            matches!(g.addr_mode(p), AddrMode::Idx(..)) || g.find16(p) == Some(HL)
        };
        // (The pointer is in HL, or in DE (`ex de,hl`), or HL holds
        // nothing needed: no copy, nothing written back)
        let hl_free = |g: &Self, p: Value| {
            let free = [H, L].iter().all(|x| {
                !g.is_locked(*x)
                    && match g.regs[x.idx()] {
                        Reg::Byte(w, _) => !g.live(w),
                        Reg::Empty => true,
                    }
            });
            match g.find16(p) {
                Some(HL) => true,
                Some(DE) => [D, E, H, L].iter().all(|x| !g.is_locked(*x)),
                _ => free,
            }
        };
        // m: the byte read from memory; a: the operand loaded into A
        let (a, m) = if pend(self, x) && pend(self, y) && o.commutative() {
            if ready(self, x) && !ready(self, y) { (y, x) } else { (x, y) }
        } else if pend(self, y) {
            (x, y)
        } else if o.commutative() {
            (y, x)
        } else {
            return false;
        };
        if self.num(a).is_some() {
            return false;
        }
        let pm = self.fold[m.0 as usize].unwrap();
        let mode = self.addr_mode(pm);
        // (through HL only when the pointer is there or HL is free and the
        // pointer in no pair: no copy, nothing written back)
        if matches!(mode, AddrMode::Abs(_)) || matches!(mode, AddrMode::Ptr) && !hl_free(self, pm) {
            return false;
        }
        // (a byte through a pointer not in BC or DE may need HL: first)
        if pend(self, a) {
            let pa = self.fold[a.0 as usize].unwrap();
            if matches!(self.addr_mode(pa), AddrMode::Ptr) && !matches!(self.find16(pa), Some(BC | DE)) {
                self.materialise(a);
            }
        }
        let op = match mode {
            AddrMode::Idx(xr, d) => Op::Idx(xr, d),
            _ => {
                self.load16(HL, pm);
                self.lock16(HL);
                ind(HL)
            }
        };
        if pend(self, a) {
            self.materialise(a);
        } else {
            self.load8(A, a);
        }
        self.overwrite(A);
        self.fold_pending[m.0 as usize] = false;
        let ops = if mn == Mn::Add { vec![r(A), op] } else { vec![op] };
        self.e(mn, ops);
        if self.o.next.djnz {
            self.zf = Some(v);
        }
        self.def8(v, A);
        true
    }

    /// Register allocation round 2 (`mem-ctr`): a DJNZ loop counter that
    /// lives in its home (the register search found no register for it
    /// across the loop) is decremented there, at its latch: `dec (ix+d)`, or
    /// `ld hl,home / dec (hl)` when HL holds nothing still needed, instead of
    /// `ld a,(home) / dec a / ld (home),a` (9 T and 3 bytes less, 19 T in an
    /// IX frame; A is kept). The latch's test reads the decrement's Z flag
    /// and the edge back finds the new count in its home. `v = x - 1`, `x`
    /// dies here and shares `v`'s home.
    fn mem_step(&mut self, v: Value, x: Value) -> bool {
        if !self.o.next.mem_ctr || !self.s2() || !self.o.next.djnz {
            return false;
        }
        let cv = self.class[v.0 as usize];
        let latch = self.cur_block;
        if !self.djnz_ctr.iter().any(|(c, l)| *l == latch && self.class[c.0 as usize] == cv) {
            return false;
        }
        if !self.same_home(v, x) || self.rm(v).is_some() || self.bloc[cv as usize].is_some() || self.w(x) != 1 {
            return false;
        }
        if !self.in_mem(x) || self.find8(x, 0, None).is_some() || !self.dies(x) {
            return false;
        }
        let h = self.home_of(v);
        let op = match h {
            Home::Ix(_) => self.hop(h, 0),
            Home::Static(_) => {
                let free = [H, L].iter().all(|r| {
                    !self.is_locked(*r)
                        && match self.regs[r.idx()] {
                            Reg::Byte(w, _) => !self.live(w),
                            Reg::Empty => true,
                        }
                });
                if !free {
                    return false;
                }
                self.overwrite16(HL);
                let a = self.himm(h, 0);
                self.e(Mn::Ld, vec![rr(HL), Op::Imm(a)]);
                ind(HL)
            }
        };
        self.pins.clear();
        self.e(Mn::Dec, vec![op]);
        self.zf = Some(v);
        self.mark_home(v);
        true
    }

    fn bin8(&mut self, v: Value, o: BinOp, mut x: Value, mut y: Value) {
        if self.fold_pending[x.0 as usize] || self.fold_pending[y.0 as usize] {
            if self.fold_alu(v, o, x, y) {
                return;
            }
            self.materialise(y);
            self.materialise(x);
        }
        if o.commutative() && self.num(x).is_some() && self.num(y).is_none() {
            std::mem::swap(&mut x, &mut y);
        }
        let k = self.num(y);
        match o {
            BinOp::Add | BinOp::Sub | BinOp::And | BinOp::Or | BinOp::Xor => {
                let mn = match o {
                    BinOp::Add => Mn::Add,
                    BinOp::Sub => Mn::Sub,
                    BinOp::And => Mn::And,
                    BinOp::Or => Mn::Or,
                    _ => Mn::Xor,
                };
                if let Some(c) = k {
                    let c = c & 0xFF;
                    if matches!((o, c), (BinOp::Add | BinOp::Sub, 1 | 0xFF)) {
                        if (o == BinOp::Add) == (c == 0xFF) && self.mem_step(v, x) {
                            return;
                        }
                        let q = self.target8(v, x);
                        if q != A {
                            self.load8(q, x);
                            self.overwrite(q);
                            let inc = (o == BinOp::Add) == (c == 1);
                            self.e(if inc { Mn::Inc } else { Mn::Dec }, vec![r(q)]);
                            if self.o.next.djnz {
                                self.zf = Some(v);
                            }
                            self.def8_in(v, q);
                            return;
                        }
                    }
                    self.load8(A, x);
                    self.overwrite(A);
                    match (o, c) {
                        (BinOp::Add | BinOp::Sub, 1) => self.e(if o == BinOp::Add { Mn::Inc } else { Mn::Dec }, vec![r(A)]),
                        // (M10a: the carry of `add a,255` is never read here)
                        (BinOp::Add | BinOp::Sub, 0xFF) if self.o.next.djnz => self.e(if o == BinOp::Add { Mn::Dec } else { Mn::Inc }, vec![r(A)]),
                        (BinOp::Add | BinOp::Sub | BinOp::Or | BinOp::Xor, 0) | (BinOp::And, 0xFF) => {}
                        (BinOp::Xor, 0xFF) => self.e(Mn::Cpl, vec![]),
                        _ => {
                            let ops = if matches!(mn, Mn::Add) { vec![r(A), n(c as i64)] } else { vec![n(c as i64)] };
                            self.e(mn, ops);
                        }
                    }
                    if self.o.next.djnz && !matches!((o, c), (BinOp::Add | BinOp::Sub | BinOp::Or | BinOp::Xor, 0) | (BinOp::And, 0xFF) | (BinOp::Xor, 0xFF)) {
                        self.zf = Some(v);
                    }
                    self.def8(v, A);
                    return;
                }
                // (`fold-load`: the operand already in A, when it dies here,
                // stays there)
                if self.o.next.fold_load && o.commutative() && x != y && self.holds(A, y, 0) && !self.holds(A, x, 0) && self.dies(y) {
                    std::mem::swap(&mut x, &mut y);
                }
                let src = if x == y {
                    Src::Reg(A)
                } else {
                    self.alu_src(y, 0)
                };
                self.load8(A, x);
                self.overwrite(A);
                let ops = if mn == Mn::Add { vec![r(A), src.op()] } else { vec![src.op()] };
                self.e(mn, ops);
                if self.o.next.djnz {
                    self.zf = Some(v);
                }
                self.def8(v, A);
            }
            BinOp::Mul => {
                if let Some(c) = k {
                    let c = c & 0xFF;
                    if c.is_power_of_two() {
                        self.load8(A, x);
                        self.overwrite(A);
                        for _ in 0..c.trailing_zeros() {
                            self.e(Mn::Add, vec![r(A), r(A)]);
                        }
                        self.def8(v, A);
                        return;
                    }
                    // M7.1 (`mul8`): by any other constant, shifts and adds
                    // in A (at most 14 instructions, 56 T from a register;
                    // the 16-bit runtime multiply was 150-300 T).
                    if self.o.next.mul8 && c != 0 {
                        if c == 0xFF {
                            self.load8(A, x);
                            self.overwrite(A);
                            self.e(Mn::Neg, vec![]);
                            self.def8(v, A);
                            return;
                        }
                        let src = self.alu_src(x, 0);
                        self.load8(A, x);
                        self.overwrite(A);
                        let top = 63 - c.leading_zeros();
                        for bit in (0..top).rev() {
                            self.e(Mn::Add, vec![r(A), r(A)]);
                            if c >> bit & 1 != 0 {
                                self.e(Mn::Add, vec![r(A), src.op()]);
                            }
                        }
                        self.def8(v, A);
                        return;
                    }
                }
                self.helper16(v, "__zxc_mul16", x, y, false, false);
            }
            BinOp::UDiv | BinOp::URem | BinOp::SDiv | BinOp::SRem => {
                let signed = matches!(o, BinOp::SDiv | BinOp::SRem);
                let name = if signed { "__zxc_sdiv16" } else { "__zxc_udiv16" };
                self.helper16(v, name, x, y, signed, matches!(o, BinOp::URem | BinOp::SRem));
            }
            BinOp::Shl | BinOp::LShr | BinOp::AShr => {
                if let Some(c) = k
                    && (1..=2).contains(&(c & 0xFF))
                {
                    let q = self.target8(v, x);
                    if q != A {
                        self.load8(q, x);
                        self.overwrite(q);
                        for _ in 0..c & 0xFF {
                            let mn = match o {
                                BinOp::Shl => Mn::Sla,
                                BinOp::LShr => Mn::Srl,
                                _ => Mn::Sra,
                            };
                            self.e(mn, vec![r(q)]);
                        }
                        self.def8_in(v, q);
                        return;
                    }
                }
                if let Some(c) = k {
                    self.load8(A, x);
                    self.overwrite(A);
                    let c = c & 0xFF;
                    if c >= 8 {
                        if o == BinOp::AShr {
                            self.e(Mn::Rla, vec![]);
                            self.e(Mn::Sbc, vec![r(A), r(A)]);
                        } else {
                            self.e(Mn::Xor, vec![r(A)]);
                        }
                    } else {
                        for _ in 0..c {
                            match o {
                                BinOp::Shl => self.e(Mn::Add, vec![r(A), r(A)]),
                                BinOp::LShr => self.e(Mn::Srl, vec![r(A)]),
                                _ => self.e(Mn::Sra, vec![r(A)]),
                            }
                        }
                    }
                    self.def8(v, A);
                    return;
                }
                // Through the 16-bit helpers: the value extended in HL.
                let name = match o {
                    BinOp::Shl => "__zxc_shl16",
                    BinOp::LShr => "__zxc_lshr16",
                    _ => "__zxc_ashr16",
                };
                self.spill_regs(RegSet::parse("AF B HL").unwrap());
                self.load_ext16(HL, x, o == BinOp::AShr);
                self.lock16(HL);
                self.load8(A, y);
                self.lock(A);
                self.rt(name);
                self.locked = 0;
                self.forget(RegSet::parse("AF B HL").unwrap());
                self.e(Mn::Ld, vec![r(A), r(L)]);
                self.def8(v, A);
            }
        }
    }

    /// 8- or 16-bit operation through a 16-bit runtime helper (HL op DE).
    fn helper16(&mut self, v: Value, name: &str, x: Value, y: Value, signed: bool, rem: bool) {
        let clob = RegSet::parse("AF BC DE HL").unwrap();
        let out = if rem { DE } else { HL };
        let saves = self.saves_begin(clob, RegSet::parse_item(out.name()).unwrap(), RegSet::parse("DE HL").unwrap(), &[x, y]);
        // `call-save`: operands that die here are not written back first
        // (kept alive by count until they are loaded, as a call's
        // arguments are)
        let bump = self.call_save();
        if bump {
            self.pins.clear();
        }
        self.spill_regs(clob);
        if bump {
            self.remaining[x.0 as usize] += 1;
            self.remaining[y.0 as usize] += 1;
        }
        // y first into DE, then x into HL (x's load cannot disturb DE).
        if self.find16(x) == Some(DE) && self.w(x) == 2 {
            self.load16(HL, x);
        }
        self.load_ext16(DE, y, signed);
        self.lock16(DE);
        self.load_ext16(HL, x, signed);
        self.lock16(HL);
        if bump {
            self.remaining[x.0 as usize] -= 1;
            self.remaining[y.0 as usize] -= 1;
        }
        self.rt(name);
        self.locked = 0;
        self.forget(clob);
        self.saves_end(&saves);
        if self.w(v) == 1 {
            self.e(Mn::Ld, vec![r(A), r(out.halves().1)]);
            self.def8(v, A);
        } else {
            self.def16(v, out);
        }
    }

    /// Get x into HL and y into DE (either order of loading).
    fn hl_de(&mut self, x: Value, y: Value) {
        if x == y {
            self.load16(HL, x);
            self.lock16(HL);
            self.load16(DE, y);
            self.lock16(DE);
            return;
        }
        if self.pair_holds(HL, y) && self.pair_holds(DE, x) {
            self.e(Mn::Ex, vec![rr(DE), rr(HL)]);
            self.regs.swap(D.idx(), H.idx());
            self.regs.swap(E.idx(), L.idx());
        }
        if self.pair_holds(HL, y) {
            // Move y out of HL first.
            self.load16(DE, y);
            self.lock16(DE);
            self.load16(HL, x);
            self.lock16(HL);
        } else {
            self.load16(HL, x);
            self.lock16(HL);
            self.load16(DE, y);
            self.lock16(DE);
        }
    }

    /// A lazy `zext t` (`Remat::Byte`) reads `t` where it is used, not
    /// where it is defined: one more use of `t` until then.
    fn count_lazy_uses(&mut self, b: BlockId) {
        for i in &self.f.block(b).insts {
            if let (Some(v), IOp::Cast(CastOp::Zext, t)) = (i.res, &i.op)
                && matches!(self.remat[v.0 as usize], Some(Remat::Byte { .. }))
            {
                self.remaining[t.0 as usize] += 1;
            }
        }
    }

    /// `x | y`, `x ^ y` or `x + y` where each byte of one operand is known
    /// to be 0 (`known_bytes`): the result's bytes are the other
    /// operand's, moved, not computed (`(hi << 8) | lo` is `ld h,hi /
    /// ld l,lo`). For `+` no carry can come out of a low byte with a 0.
    fn bytes_only16(&mut self, v: Value, x: Value, y: Value) -> bool {
        if self.o.debug || x == y {
            return false;
        }
        let z = |s: &Self, a: Value, k: usize| s.kb.get(a.0 as usize).is_some_and(|b| b[k] == Some(0));
        // `base` keeps its high byte (the other's is 0); the low byte is
        // base's when the other's is 0, else the other's (base's is 0).
        let (base, other) = if z(self, y, 1) {
            (x, y)
        } else if z(self, x, 1) {
            (y, x)
        } else {
            return false;
        };
        let other_low = if z(self, other, 0) {
            false
        } else if z(self, base, 0) {
            true
        } else {
            return false;
        };
        let p = self.target16(v, base);
        self.load16(p, base);
        let (hi, lo) = p.halves();
        if other_low {
            // (base's low byte is 0 and needed no more: no copy kept.)
            self.lock(hi);
            self.overwrite(lo);
            self.load_byte(lo, other, 0);
            self.unlock(hi);
        }
        self.lock16(p);
        self.overwrite16(p);
        self.locked = 0;
        for u in [x, y] {
            if let Some(Remat::Byte { src, .. }) = self.rm(u).cloned() {
                self.remaining[src.0 as usize] = self.remaining[src.0 as usize].saturating_sub(1);
            }
        }
        self.def16(v, p);
        true
    }

    fn bin16(&mut self, v: Value, o: BinOp, mut x: Value, mut y: Value) {
        if o.commutative() && self.num(x).is_some() && self.num(y).is_none() {
            std::mem::swap(&mut x, &mut y);
        }
        let k = self.num(y).map(|c| c & 0xFFFF);
        if k.is_none() && self.o.known_bytes && matches!(o, BinOp::Or | BinOp::Xor | BinOp::Add) && self.bytes_only16(v, x, y) {
            return;
        }
        match o {
            BinOp::Add | BinOp::Sub => {
                let k = k.map(|c| if o == BinOp::Sub { c.wrapping_neg() & 0xFFFF } else { c });
                if let Some(c) = k {
                    let s = c as u16 as i16;
                    // (`chain-walk`: HL is `x + kk` after a word store)
                    if let Some((wp, kk)) = self.walk_in
                        && wp == x
                        && (0..=3).contains(&(s - kk))
                        && [H, L].iter().all(|y| self.regs[y.idx()] == Reg::Empty && !self.is_locked(*y))
                    {
                        self.walk_in = None;
                        self.overwrite16(HL);
                        for _ in 0..s - kk {
                            self.e(Mn::Inc, vec![rr(HL)]);
                        }
                        self.def16(v, HL);
                        return;
                    }
                    if c & 0xFF == 0 && c != 0 {
                        // Whole pages: only the high byte changes.
                        let p = self.target16(v, x);
                        self.load16(p, x);
                        self.lock16(p);
                        self.overwrite16(p);
                        let (h, _) = p.halves();
                        let k = (c >> 8) as u8;
                        match k {
                            1..=3 => (0..k).for_each(|_| self.e(Mn::Inc, vec![r(h)])),
                            0xFD..=0xFF => (0..k.wrapping_neg()).for_each(|_| self.e(Mn::Dec, vec![r(h)])),
                            _ => {
                                self.clobber(A);
                                self.e(Mn::Ld, vec![r(A), r(h)]);
                                self.e(Mn::Add, vec![r(A), n(k as i64)]);
                                self.e(Mn::Ld, vec![r(h), r(A)]);
                            }
                        }
                        self.locked = 0;
                        self.def16(v, p);
                        return;
                    }
                    if (-3..=3).contains(&s) {
                        let p = self.target16(v, x);
                        self.load16(p, x);
                        self.overwrite16(p);
                        for _ in 0..s.unsigned_abs() {
                            self.e(if s > 0 { Mn::Inc } else { Mn::Dec }, vec![rr(p)]);
                        }
                        self.def16(v, p);
                        return;
                    }
                    // M7.1 (`field-off`): a pointer in BC or DE plus a
                    // field's offset: `ld hl,K / add hl,bc` (21 T) instead
                    // of copying it to HL and the offset to DE (29 T).
                    if self.o.next.field_off
                        && let Some(q) = [BC, DE].into_iter().find(|q| self.pair_holds(*q, x))
                        && !self.pair_holds(HL, x)
                    {
                        self.lock16(q);
                        self.clobber16(HL);
                        self.e(Mn::Ld, vec![rr(HL), n(c as i64)]);
                        self.e(Mn::Add, vec![rr(HL), rr(q)]);
                        self.locked = 0;
                        self.def16(v, HL);
                        return;
                    }
                    self.load16(HL, x);
                    self.lock16(HL);
                    self.clobber16(DE);
                    self.e(Mn::Ld, vec![rr(DE), n(c as i64)]);
                    self.overwrite16(HL);
                    self.e(Mn::Add, vec![rr(HL), rr(DE)]);
                    self.def16(v, HL);
                    return;
                }
                if x == y && o == BinOp::Add {
                    self.load16(HL, x);
                    self.lock16(HL);
                    self.overwrite16(HL);
                    self.e(Mn::Add, vec![rr(HL), rr(HL)]);
                    self.locked = 0;
                    self.def16(v, HL);
                    return;
                }
                // An operand already in BC or DE is added from there.
                let other = |g: &Self, a: Value| g.find16(a).filter(|p| *p != HL);
                let (a, b) = if other(self, y).is_some() {
                    (x, y)
                } else if o == BinOp::Add && other(self, x).is_some() {
                    (y, x)
                } else {
                    (x, y)
                };
                if let Some(q) = other(self, b)
                    && a != b
                {
                    self.lock16(q);
                    self.load16(HL, a);
                    self.lock16(HL);
                    self.overwrite16(HL);
                    if o == BinOp::Add {
                        self.e(Mn::Add, vec![rr(HL), rr(q)]);
                    } else {
                        self.e(Mn::Or, vec![r(A)]);
                        self.e(Mn::Sbc, vec![rr(HL), rr(q)]);
                    }
                    self.locked = 0;
                    self.def16(v, HL);
                    return;
                }
                self.hl_de(x, y);
                self.overwrite16(HL);
                if o == BinOp::Add {
                    self.e(Mn::Add, vec![rr(HL), rr(DE)]);
                } else {
                    self.e(Mn::Or, vec![r(A)]);
                    self.e(Mn::Sbc, vec![rr(HL), rr(DE)]);
                }
                self.def16(v, HL);
            }
            BinOp::And | BinOp::Or | BinOp::Xor => {
                let mn = match o {
                    BinOp::And => Mn::And,
                    BinOp::Or => Mn::Or,
                    _ => Mn::Xor,
                };
                if let Some(c) = k {
                    let p = self.target16(v, x);
                    self.load16(p, x);
                    self.lock16(p);
                    self.clobber(A);
                    self.overwrite16(p);
                    let (hi, lo) = p.halves();
                    for (reg, byte) in [(hi, (c >> 8) as u8), (lo, c as u8)] {
                        match (o, byte) {
                            (BinOp::And, 0xFF) | (BinOp::Or | BinOp::Xor, 0) => {}
                            (BinOp::And, 0) => self.e(Mn::Ld, vec![r(reg), n(0)]),
                            (BinOp::Or, 0xFF) => self.e(Mn::Ld, vec![r(reg), n(0xFF)]),
                            _ => {
                                self.e(Mn::Ld, vec![r(A), r(reg)]);
                                if (o, byte) == (BinOp::Xor, 0xFF) {
                                    self.e(Mn::Cpl, vec![]);
                                } else {
                                    self.e(mn, vec![n(byte as i64)]);
                                }
                                self.e(Mn::Ld, vec![r(reg), r(A)]);
                            }
                        }
                    }
                    self.locked = 0;
                    self.def16(v, p);
                    return;
                }
                self.hl_de(x, y);
                self.clobber(A);
                self.overwrite16(HL);
                for (a, b) in [(H, D), (L, E)] {
                    self.e(Mn::Ld, vec![r(A), r(a)]);
                    self.e(mn, vec![r(b)]);
                    self.e(Mn::Ld, vec![r(a), r(A)]);
                }
                self.def16(v, HL);
            }
            BinOp::Mul => {
                if let Some(c) = k
                    && c.count_ones() <= 8
                {
                    self.mul16_const(v, x, c);
                    return;
                }
                self.helper16(v, "__zxc_mul16", x, y, false, false);
            }
            BinOp::UDiv | BinOp::URem if k.is_some_and(|c| c.is_power_of_two()) => {
                let c = k.unwrap();
                if o == BinOp::URem {
                    self.bin16_masks(v, x, c - 1);
                } else {
                    self.shift16_const(v, BinOp::LShr, x, c.trailing_zeros() as u64);
                }
            }
            BinOp::UDiv | BinOp::URem | BinOp::SDiv | BinOp::SRem => {
                let signed = matches!(o, BinOp::SDiv | BinOp::SRem);
                let name = if signed { "__zxc_sdiv16" } else { "__zxc_udiv16" };
                self.helper16(v, name, x, y, signed, matches!(o, BinOp::URem | BinOp::SRem));
            }
            BinOp::Shl | BinOp::LShr | BinOp::AShr => {
                if let Some(c) = k {
                    self.shift16_const(v, o, x, c);
                    return;
                }
                let name = match o {
                    BinOp::Shl => "__zxc_shl16",
                    BinOp::LShr => "__zxc_lshr16",
                    _ => "__zxc_ashr16",
                };
                let clob = RegSet::parse("AF B HL").unwrap();
                self.spill_regs(clob | RegSet::parse("DE").unwrap());
                self.hl_de(x, y);
                // Count: 255 when the high byte is set.
                self.clobber(A);
                let l = self.new_label("k");
                self.e(Mn::Ld, vec![r(A), r(D)]);
                self.e(Mn::Or, vec![r(A)]);
                self.e(Mn::Ld, vec![r(A), r(E)]);
                self.e(Mn::Jr, vec![cc(Cc::Z), lab(&l)]);
                self.e(Mn::Ld, vec![r(A), n(255)]);
                self.label(&l);
                self.overwrite16(HL);
                self.rt(name);
                self.locked = 0;
                self.forget(clob);
                self.def16(v, HL);
            }
        }
    }

    fn bin16_masks(&mut self, v: Value, x: Value, mask: u64) {
        self.load16(HL, x);
        self.lock16(HL);
        self.clobber(A);
        self.overwrite16(HL);
        for (reg, byte) in [(H, (mask >> 8) as u8), (L, mask as u8)] {
            match byte {
                0xFF => {}
                0 => self.e(Mn::Ld, vec![r(reg), n(0)]),
                b => {
                    self.e(Mn::Ld, vec![r(A), r(reg)]);
                    self.e(Mn::And, vec![n(b as i64)]);
                    self.e(Mn::Ld, vec![r(reg), r(A)]);
                }
            }
        }
        self.def16(v, HL);
    }

    fn mul16_const(&mut self, v: Value, x: Value, c: u64) {
        self.load16(HL, x);
        self.lock16(HL);
        if c == 0 {
            self.overwrite16(HL);
            self.e(Mn::Ld, vec![rr(HL), n(0)]);
            self.def16(v, HL);
            return;
        }
        let top = 63 - c.leading_zeros();
        let needs_de = c.count_ones() > 1;
        if needs_de {
            self.load16(DE, x);
            self.lock16(DE);
        }
        self.overwrite16(HL);
        for bit in (0..top).rev() {
            self.e(Mn::Add, vec![rr(HL), rr(HL)]);
            if c >> bit & 1 != 0 {
                self.e(Mn::Add, vec![rr(HL), rr(DE)]);
            }
        }
        self.def16(v, HL);
    }

    fn shift16_const(&mut self, v: Value, o: BinOp, x: Value, c: u64) {
        let mut p = if c < 16 { self.target16(v, x) } else { HL };
        // `add hl,hl` (11 T) beats `sla l / rl h` (16 T) unless the value
        // is shifted where it is.
        if o == BinOp::Shl && (1..8).contains(&c) && c != 7 && p != HL && !(self.dies(x) && self.pair_holds(p, x)) {
            p = HL;
        }
        if c == 7 {
            // Seven places: one bit the other way through A and carry,
            // and a byte move.
            self.load16(p, x);
            self.lock16(p);
            self.clobber(A);
            self.overwrite16(p);
            let (h, l) = p.halves();
            match o {
                BinOp::Shl => {
                    self.e(Mn::Ld, vec![r(A), r(h)]);
                    self.e(Mn::Rra, vec![]);
                    self.e(Mn::Ld, vec![r(A), r(l)]);
                    self.e(Mn::Rra, vec![]);
                    self.e(Mn::Ld, vec![r(h), r(A)]);
                    self.e(Mn::Ld, vec![r(A), n(0)]);
                    self.e(Mn::Rra, vec![]);
                    self.e(Mn::Ld, vec![r(l), r(A)]);
                }
                _ => {
                    self.e(Mn::Ld, vec![r(A), r(l)]);
                    self.e(Mn::Rla, vec![]);
                    self.e(Mn::Ld, vec![r(A), r(h)]);
                    self.e(Mn::Rla, vec![]);
                    self.e(Mn::Ld, vec![r(l), r(A)]);
                    if o == BinOp::AShr {
                        self.e(Mn::Sbc, vec![r(A), r(A)]);
                    } else {
                        self.e(Mn::Ld, vec![r(A), n(0)]);
                        self.e(Mn::Rla, vec![]);
                    }
                    self.e(Mn::Ld, vec![r(h), r(A)]);
                }
            }
            self.locked = 0;
            self.forget(RegSet::parse("A").unwrap());
            self.def16(v, p);
            return;
        }
        // M7.1 (`shift24`): right by 5 or 6 as left by 3 or 2 into a
        // third byte in A, then a byte move (LShr 6: 42 T for 96).
        if self.o.next.shift24 && matches!(o, BinOp::LShr | BinOp::AShr) && (c == 5 || c == 6) {
            self.load16(HL, x);
            self.lock16(HL);
            self.clobber(A);
            self.overwrite16(HL);
            if o == BinOp::AShr {
                self.e(Mn::Ld, vec![r(A), r(H)]);
                self.e(Mn::Rla, vec![]);
                self.e(Mn::Sbc, vec![r(A), r(A)]);
            } else {
                self.e(Mn::Xor, vec![r(A)]);
            }
            for _ in 0..8 - c {
                self.e(Mn::Add, vec![rr(HL), rr(HL)]);
                self.e(Mn::Rla, vec![]);
            }
            self.e(Mn::Ld, vec![r(L), r(H)]);
            self.e(Mn::Ld, vec![r(H), r(A)]);
            self.locked = 0;
            self.forget(RegSet::parse("A").unwrap());
            self.def16(v, HL);
            return;
        }
        if p != HL {
            self.load16(p, x);
            self.lock16(p);
            if o == BinOp::AShr && c >= 8 {
                self.clobber(A);
            }
            self.overwrite16(p);
            let (h, l) = p.halves();
            let mut c = c;
            if c >= 8 {
                match o {
                    BinOp::Shl => {
                        self.e(Mn::Ld, vec![r(h), r(l)]);
                        self.e(Mn::Ld, vec![r(l), n(0)]);
                    }
                    BinOp::LShr => {
                        self.e(Mn::Ld, vec![r(l), r(h)]);
                        self.e(Mn::Ld, vec![r(h), n(0)]);
                    }
                    _ => {
                        self.e(Mn::Ld, vec![r(l), r(h)]);
                        self.e(Mn::Ld, vec![r(A), r(h)]);
                        self.e(Mn::Rla, vec![]);
                        self.e(Mn::Sbc, vec![r(A), r(A)]);
                        self.e(Mn::Ld, vec![r(h), r(A)]);
                    }
                }
                c -= 8;
                for _ in 0..c {
                    match o {
                        BinOp::Shl => self.e(Mn::Sla, vec![r(h)]),
                        BinOp::LShr => self.e(Mn::Srl, vec![r(l)]),
                        _ => self.e(Mn::Sra, vec![r(l)]),
                    }
                }
            } else {
                for _ in 0..c {
                    match o {
                        BinOp::Shl => {
                            self.e(Mn::Sla, vec![r(l)]);
                            self.e(Mn::Rl, vec![r(h)]);
                        }
                        BinOp::LShr => {
                            self.e(Mn::Srl, vec![r(h)]);
                            self.e(Mn::Rr, vec![r(l)]);
                        }
                        _ => {
                            self.e(Mn::Sra, vec![r(h)]);
                            self.e(Mn::Rr, vec![r(l)]);
                        }
                    }
                }
            }
            self.locked = 0;
            self.def16(v, p);
            return;
        }
        self.load16(HL, x);
        self.lock16(HL);
        if o == BinOp::AShr && c >= 8 {
            self.clobber(A);
        }
        self.overwrite16(HL);
        let mut c = c.min(16);
        if c >= 16 {
            if o == BinOp::AShr {
                self.e(Mn::Ld, vec![r(A), r(H)]);
                self.e(Mn::Rla, vec![]);
                self.e(Mn::Sbc, vec![r(A), r(A)]);
                self.e(Mn::Ld, vec![r(H), r(A)]);
                self.e(Mn::Ld, vec![r(L), r(A)]);
            } else {
                self.e(Mn::Ld, vec![rr(HL), n(0)]);
            }
            self.def16(v, HL);
            return;
        }
        if c >= 8 {
            match o {
                BinOp::Shl => {
                    self.e(Mn::Ld, vec![r(H), r(L)]);
                    self.e(Mn::Ld, vec![r(L), n(0)]);
                }
                BinOp::LShr => {
                    self.e(Mn::Ld, vec![r(L), r(H)]);
                    self.e(Mn::Ld, vec![r(H), n(0)]);
                }
                _ => {
                    self.e(Mn::Ld, vec![r(L), r(H)]);
                    self.e(Mn::Ld, vec![r(A), r(H)]);
                    self.e(Mn::Rla, vec![]);
                    self.e(Mn::Sbc, vec![r(A), r(A)]);
                    self.e(Mn::Ld, vec![r(H), r(A)]);
                }
            }
            c -= 8;
            for _ in 0..c {
                match o {
                    BinOp::Shl => self.e(Mn::Sla, vec![r(H)]),
                    BinOp::LShr => self.e(Mn::Srl, vec![r(L)]),
                    _ => self.e(Mn::Sra, vec![r(L)]),
                }
            }
            self.def16(v, HL);
            return;
        }
        for _ in 0..c {
            match o {
                BinOp::Shl => self.e(Mn::Add, vec![rr(HL), rr(HL)]),
                BinOp::LShr => {
                    self.e(Mn::Srl, vec![r(H)]);
                    self.e(Mn::Rr, vec![r(L)]);
                }
                _ => {
                    self.e(Mn::Sra, vec![r(H)]);
                    self.e(Mn::Rr, vec![r(L)]);
                }
            }
        }
        self.def16(v, HL);
    }

    fn bin32(&mut self, v: Value, o: BinOp, x: Value, y: Value) {
        let (ox, oy) = (self.opnd(x), self.opnd(y));
        self.home_of(v);
        match o {
            BinOp::Add | BinOp::Sub => self.addsub32(v, o == BinOp::Sub, ox, oy),
            BinOp::And | BinOp::Or | BinOp::Xor => {
                let mn = match o {
                    BinOp::And => Mn::And,
                    BinOp::Or => Mn::Or,
                    _ => Mn::Xor,
                };
                self.bytes32(v, ox, oy, |g, src| g.e(mn, vec![src]));
            }
            BinOp::Mul | BinOp::UDiv | BinOp::SDiv | BinOp::URem | BinOp::SRem => {
                let clob = RegSet::parse("AF BC DE HL").unwrap();
                self.spill_regs(clob);
                self.copy32_to_sym(ox, "__zxc_l");
                self.copy32_to_sym(oy, "__zxc_r");
                let name = match o {
                    BinOp::Mul => "__zxc_mul32",
                    BinOp::UDiv | BinOp::URem => "__zxc_udiv32",
                    _ => "__zxc_sdiv32",
                };
                self.rt(name);
                self.forget(clob);
                let from = if matches!(o, BinOp::URem | BinOp::SRem) { "__zxc_r" } else { "__zxc_l" };
                for k in 0..2u8 {
                    self.e(Mn::Ld, vec![rr(HL), Op::Mem(Imm::sym(from, 2 * k as i32))]);
                    self.store_word(HL, v, k);
                }
            }
            BinOp::Shl | BinOp::LShr | BinOp::AShr if matches!(oy, Opnd::N(_)) => {
                let Opnd::N(c) = oy else { unreachable!() };
                self.shift32_const(v, o, ox, c);
            }
            BinOp::Shl | BinOp::LShr | BinOp::AShr => {
                let clob = RegSet::parse("AF B DE HL").unwrap();
                self.spill_regs(clob);
                // Count into A (255 when beyond a byte).
                match oy {
                    Opnd::N(c) => {
                        self.clobber(A);
                        self.e(Mn::Ld, vec![r(A), n(c.min(255) as i64)]);
                    }
                    Opnd::V(_) => {
                        self.load_a_byte(oy, 1);
                        for k in 2..4u8 {
                            let s = self.byte_src32(oy, k);
                            self.e(Mn::Or, vec![s]);
                        }
                        self.locked = 0;
                        let l = self.new_label("k");
                        self.load_a_byte_keep(oy, 0);
                        self.e(Mn::Jr, vec![cc(Cc::Z), lab(&l)]);
                        self.e(Mn::Ld, vec![r(A), n(255)]);
                        self.label(&l);
                    }
                }
                self.lock(A);
                self.load_word(HL, ox, 0);
                self.load_word(DE, ox, 1);
                let name = match o {
                    BinOp::Shl => "__zxc_shl32",
                    BinOp::LShr => "__zxc_lshr32",
                    _ => "__zxc_ashr32",
                };
                self.rt(name);
                self.locked = 0;
                self.forget(clob);
                self.store_word(HL, v, 0);
                self.store_word(DE, v, 1);
            }
        }
        self.mark_home(v);
    }

    /// A 32-bit shift by a constant in DEHL: whole bytes moved, then at
    /// most seven single-bit steps over the bytes that are not just zero
    /// or sign fill.
    fn shift32_const(&mut self, v: Value, o: BinOp, x: Opnd, c: u64) {
        let clob = RegSet::parse("AF DE HL").unwrap();
        self.spill_regs(clob);
        self.clobber(A);
        self.load_word(HL, x, 0);
        self.load_word(DE, x, 1);
        let c = if o == BinOp::AShr { c.min(31) } else { c };
        if c >= 32 {
            self.e(Mn::Ld, vec![rr(HL), n(0)]);
            self.e(Mn::Ld, vec![rr(DE), n(0)]);
        } else {
            let (q, bits) = ((c / 8) as usize, c % 8);
            // Bytes from the least significant: L H E D.
            let regs = [L, H, E, D];
            match o {
                BinOp::Shl => {
                    match q {
                        0 => {}
                        1 => {
                            self.e(Mn::Ld, vec![r(D), r(E)]);
                            self.e(Mn::Ld, vec![r(E), r(H)]);
                            self.e(Mn::Ld, vec![r(H), r(L)]);
                            self.e(Mn::Ld, vec![r(L), n(0)]);
                        }
                        2 => {
                            self.e(Mn::Ex, vec![rr(DE), rr(HL)]);
                            self.e(Mn::Ld, vec![rr(HL), n(0)]);
                        }
                        _ => {
                            self.e(Mn::Ld, vec![r(D), r(L)]);
                            self.e(Mn::Ld, vec![r(E), n(0)]);
                            self.e(Mn::Ld, vec![rr(HL), n(0)]);
                        }
                    }
                    for _ in 0..bits {
                        // The low q bytes are zero.
                        match q {
                            0 => {
                                self.e(Mn::Add, vec![rr(HL), rr(HL)]);
                                self.e(Mn::Rl, vec![r(E)]);
                                self.e(Mn::Rl, vec![r(D)]);
                            }
                            _ => {
                                self.e(Mn::Sla, vec![r(regs[q])]);
                                for &x in &regs[q + 1..] {
                                    self.e(Mn::Rl, vec![r(x)]);
                                }
                            }
                        }
                    }
                }
                _ => {
                    let signed = o == BinOp::AShr;
                    if signed && q > 0 {
                        self.e(Mn::Ld, vec![r(A), r(D)]);
                        self.e(Mn::Rla, vec![]);
                        self.e(Mn::Sbc, vec![r(A), r(A)]);
                    }
                    let fill = if signed { r(A) } else { n(0) };
                    match q {
                        0 => {}
                        1 => {
                            self.e(Mn::Ld, vec![r(L), r(H)]);
                            self.e(Mn::Ld, vec![r(H), r(E)]);
                            self.e(Mn::Ld, vec![r(E), r(D)]);
                            self.e(Mn::Ld, vec![r(D), fill]);
                        }
                        2 => {
                            self.e(Mn::Ex, vec![rr(DE), rr(HL)]);
                            self.e(Mn::Ld, vec![r(D), fill.clone()]);
                            self.e(Mn::Ld, vec![r(E), fill]);
                        }
                        _ => {
                            self.e(Mn::Ld, vec![r(L), r(D)]);
                            self.e(Mn::Ld, vec![r(H), fill.clone()]);
                            self.e(Mn::Ld, vec![r(D), fill.clone()]);
                            self.e(Mn::Ld, vec![r(E), fill]);
                        }
                    }
                    // The top q bytes are fill: shifting them changes
                    // nothing, so the shift starts at the highest other
                    // byte (its own top bit is the fill for SRA).
                    let top = 3 - q;
                    for _ in 0..bits {
                        self.e(if signed { Mn::Sra } else { Mn::Srl }, vec![r(regs[top])]);
                        for &x in regs[..top].iter().rev() {
                            self.e(Mn::Rr, vec![r(x)]);
                        }
                    }
                }
            }
        }
        self.store_word(HL, v, 0);
        self.store_word(DE, v, 1);
        self.forget(clob);
    }

    /// `ld a,(byte k)` without touching flags or the cache.
    fn load_a_byte_keep(&mut self, v: Opnd, k: u8) {
        match v {
            Opnd::N(c) => self.e(Mn::Ld, vec![r(A), n((c >> (8 * k)) as i64 & 0xFF)]),
            Opnd::V(v) => {
                let h = self.home[v.0 as usize].unwrap_or(Home::Static(0));
                let o = self.hop(h, k as i32);
                self.e(Mn::Ld, vec![r(A), o]);
            }
        }
    }

    /// Byte `k` of a 32-bit operand as an ALU source (static homes through
    /// `(hl)`: HL is loaded with the byte's address).
    fn byte_src32(&mut self, v: Opnd, k: u8) -> Op {
        match v {
            Opnd::N(c) => n((c >> (8 * k)) as i64 & 0xFF),
            Opnd::V(v) => match self.home[v.0 as usize].unwrap_or(Home::Static(0)) {
                Home::Ix(d) => Op::Idx(R16::IX, d + k as i16),
                h @ Home::Static(_) => {
                    let i = self.himm(h, k as i32);
                    self.drop16(HL);
                    self.e(Mn::Ld, vec![rr(HL), Op::Imm(i)]);
                    ind(HL)
                }
            },
        }
    }

    fn addsub32(&mut self, v: Value, sub: bool, x: Opnd, y: Opnd) {
        self.clobber16(HL);
        self.clobber16(DE);
        for k in 0..2u8 {
            self.load_word(HL, x, k);
            self.load_word(DE, y, k);
            match (sub, k) {
                (false, 0) => self.e(Mn::Add, vec![rr(HL), rr(DE)]),
                (false, _) => self.e(Mn::Adc, vec![rr(HL), rr(DE)]),
                (true, 0) => {
                    self.e(Mn::Or, vec![r(A)]);
                    self.e(Mn::Sbc, vec![rr(HL), rr(DE)]);
                }
                (true, _) => self.e(Mn::Sbc, vec![rr(HL), rr(DE)]),
            }
            self.store_word(HL, v, k);
        }
        self.forget(RegSet::parse("HL DE").unwrap());
    }

    /// Byte-wise `v = x op y` through A.
    fn bytes32(&mut self, v: Value, x: Opnd, y: Opnd, op: impl Fn(&mut Self, Op)) {
        self.clobber(A);
        self.clobber16(HL);
        for k in 0..4u8 {
            let s = self.byte_src32(y, k);
            self.load_a_byte_keep(x, k);
            op(self, s);
            self.store_a_byte(v, k);
        }
        self.forget(RegSet::parse("A HL").unwrap());
    }

    fn copy32_to_sym(&mut self, x: Opnd, sym: &str) {
        for k in 0..2u8 {
            self.load_word(HL, x, k);
            self.e(Mn::Ld, vec![Op::Mem(Imm::sym(sym, 2 * k as i32)), rr(HL)]);
        }
        self.forget(RegSet::parse("HL").unwrap());
    }

    fn copy32(&mut self, dst: Value, src: Opnd) {
        for k in 0..2u8 {
            self.load_word(HL, src, k);
            self.store_word(HL, dst, k);
        }
        self.forget(RegSet::parse("HL").unwrap());
        self.mark_home(dst);
    }

    fn un(&mut self, v: Value, o: UnOp, x: Value) {
        match (self.w(v), o) {
            (1, _) => {
                self.load8(A, x);
                self.overwrite(A);
                match (self.f.ty(v), o) {
                    (Ty::I1, UnOp::Not) => self.e(Mn::Xor, vec![n(1)]),
                    (Ty::I1, UnOp::Neg) => {}
                    (_, UnOp::Neg) => self.e(Mn::Neg, vec![]),
                    (_, UnOp::Not) => self.e(Mn::Cpl, vec![]),
                }
                self.def8(v, A);
            }
            (2, _) => {
                self.load16(HL, x);
                self.lock16(HL);
                self.clobber(A);
                self.overwrite16(HL);
                if o == UnOp::Neg {
                    self.e(Mn::Xor, vec![r(A)]);
                    self.e(Mn::Sub, vec![r(L)]);
                    self.e(Mn::Ld, vec![r(L), r(A)]);
                    self.e(Mn::Sbc, vec![r(A), r(A)]);
                    self.e(Mn::Sub, vec![r(H)]);
                    self.e(Mn::Ld, vec![r(H), r(A)]);
                } else {
                    for x in [H, L] {
                        self.e(Mn::Ld, vec![r(A), r(x)]);
                        self.e(Mn::Cpl, vec![]);
                        self.e(Mn::Ld, vec![r(x), r(A)]);
                    }
                }
                self.def16(v, HL);
            }
            (4, UnOp::Neg) => {
                self.home_of(v);
                let ox = self.opnd(x);
                self.addsub32(v, true, Opnd::N(0), ox);
                self.mark_home(v);
            }
            (4, UnOp::Not) => {
                self.home_of(v);
                let ox = self.opnd(x);
                self.bytes32(v, ox, Opnd::N(0), |g, _| g.e(Mn::Cpl, vec![]));
                self.mark_home(v);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ compare

    /// Set the flags for `x op y`; returns the condition meaning "true".
    fn cmp(&mut self, o: CmpOp, mut x: Value, mut y: Value) -> Cc {
        let mut o = o;
        if self.num(x).is_some() && self.num(y).is_none() {
            std::mem::swap(&mut x, &mut y);
            o = o.swapped();
        }
        let w = self.w(x);
        let mask = if w >= 4 { 0xFFFF_FFFFu64 } else { (1u64 << (8 * w)) - 1 };
        // x > c  ->  x >= c+1 ; x <= c  ->  x < c+1 (when c+1 fits).
        if let Some(c) = self.num(y) {
            let smax = mask >> 1;
            let (lim, flip) = match o {
                CmpOp::Ugt | CmpOp::Ule => (mask, false),
                CmpOp::Sgt | CmpOp::Sle => (smax, true),
                _ => (u64::MAX, false),
            };
            if lim != u64::MAX {
                if c == lim {
                    // x > max is false, x <= max is true.
                    let t = matches!(o, CmpOp::Ule | CmpOp::Sle);
                    self.overwrite(A);
                    self.e(Mn::Xor, vec![r(A)]);
                    return if t { Cc::Z } else { Cc::Nz };
                }
                let _ = flip;
                let c1 = (c + 1) & mask;
                let no = match o {
                    CmpOp::Ugt => CmpOp::Uge,
                    CmpOp::Ule => CmpOp::Ult,
                    CmpOp::Sgt => CmpOp::Sge,
                    _ => CmpOp::Slt,
                };
                return self.cmp_k(no, x, c1, w);
            }
            return self.cmp_k(o, x, c, w);
        }
        match o {
            CmpOp::Ugt | CmpOp::Ule | CmpOp::Sgt | CmpOp::Sle => {
                std::mem::swap(&mut x, &mut y);
                o = o.swapped();
            }
            _ => {}
        }
        match w {
            1 => {
                let src = if x == y { Src::Reg(A) } else { self.alu_src(y, 0) };
                self.load8(A, x);
                match o {
                    CmpOp::Eq | CmpOp::Ne | CmpOp::Ult | CmpOp::Uge => {
                        self.e(Mn::Cp, vec![src.op()]);
                        ucc(o)
                    }
                    _ => {
                        self.overwrite(A);
                        self.e(Mn::Sub, vec![src.op()]);
                        self.sv()
                    }
                }
                .then_signed(o)
            }
            2 => {
                let px = self.find16(x).unwrap_or(HL);
                self.load16(px, x);
                self.lock16(px);
                let py = if x == y {
                    px
                } else {
                    let p = self.find16(y).filter(|p| *p != px).unwrap_or(if px == DE { HL } else { DE });
                    self.load16(p, y);
                    self.lock16(p);
                    p
                };
                self.clobber(A);
                let ((xh, xl), (yh, yl)) = (px.halves(), py.halves());
                match o {
                    CmpOp::Eq | CmpOp::Ne => {
                        let l = self.new_label("c");
                        self.e(Mn::Ld, vec![r(A), r(xl)]);
                        self.e(Mn::Cp, vec![r(yl)]);
                        self.e(Mn::Jr, vec![cc(Cc::Nz), lab(&l)]);
                        self.e(Mn::Ld, vec![r(A), r(xh)]);
                        self.e(Mn::Cp, vec![r(yh)]);
                        self.label(&l);
                        ucc(o)
                    }
                    _ => {
                        self.e(Mn::Ld, vec![r(A), r(xl)]);
                        self.e(Mn::Sub, vec![r(yl)]);
                        self.e(Mn::Ld, vec![r(A), r(xh)]);
                        self.e(Mn::Sbc, vec![r(A), r(yh)]);
                        if o.is_signed() { self.sv().then_signed(o) } else { ucc(o) }
                    }
                }
            }
            _ => self.cmp32(o, self.opnd(x), self.opnd(y)),
        }
    }

    /// After a subtraction in A: make S mean "less than" (S xor V).
    fn sv(&mut self) -> Cc {
        let l = self.new_label("s");
        self.e(Mn::Jp, vec![cc(Cc::Po), lab(&l)]);
        self.e(Mn::Xor, vec![n(0x80)]);
        self.label(&l);
        Cc::M
    }

    /// `x op c` for a constant (Ugt/Ule/Sgt/Sle already rewritten).
    fn cmp_k(&mut self, o: CmpOp, x: Value, c: u64, w: u16) -> Cc {
        match w {
            1 => {
                let c = c as u8;
                if c == 0 && matches!(o, CmpOp::Eq | CmpOp::Ne) && self.zf == Some(x) {
                    return ucc(o);
                }
                self.load8(A, x);
                match o {
                    CmpOp::Eq | CmpOp::Ne if c == 0 => {
                        self.e(Mn::Or, vec![r(A)]);
                        ucc(o)
                    }
                    CmpOp::Eq | CmpOp::Ne | CmpOp::Ult | CmpOp::Uge => {
                        self.e(Mn::Cp, vec![n(c as i64)]);
                        ucc(o)
                    }
                    _ => {
                        // Signed: flip the sign bits, compare unsigned.
                        self.overwrite(A);
                        self.e(Mn::Xor, vec![n(0x80)]);
                        self.e(Mn::Cp, vec![n((c ^ 0x80) as i64)]);
                        ucc(if o == CmpOp::Slt { CmpOp::Ult } else { CmpOp::Uge })
                    }
                }
            }
            2 => {
                let px = self.find16(x).unwrap_or(HL);
                self.load16(px, x);
                self.lock16(px);
                self.clobber(A);
                let (xh, xl) = px.halves();
                let (ch, cl) = ((c >> 8) as u8 as i64, c as u8 as i64);
                match o {
                    CmpOp::Eq | CmpOp::Ne if c == 0 => {
                        self.e(Mn::Ld, vec![r(A), r(xh)]);
                        self.e(Mn::Or, vec![r(xl)]);
                        ucc(o)
                    }
                    CmpOp::Eq | CmpOp::Ne => {
                        let l = self.new_label("c");
                        self.e(Mn::Ld, vec![r(A), r(xl)]);
                        self.e(Mn::Cp, vec![n(cl)]);
                        self.e(Mn::Jr, vec![cc(Cc::Nz), lab(&l)]);
                        self.e(Mn::Ld, vec![r(A), r(xh)]);
                        self.e(Mn::Cp, vec![n(ch)]);
                        self.label(&l);
                        ucc(o)
                    }
                    CmpOp::Slt | CmpOp::Sge if c == 0 => {
                        self.e(Mn::Bit, vec![n(7), r(xh)]);
                        if o == CmpOp::Slt { Cc::Nz } else { Cc::Z }
                    }
                    _ => {
                        self.e(Mn::Ld, vec![r(A), r(xl)]);
                        self.e(Mn::Sub, vec![n(cl)]);
                        self.e(Mn::Ld, vec![r(A), r(xh)]);
                        self.e(Mn::Sbc, vec![r(A), n(ch)]);
                        if o.is_signed() { self.sv().then_signed(o) } else { ucc(o) }
                    }
                }
            }
            _ => self.cmp32(o, self.opnd(x), Opnd::N(c)),
        }
    }

    fn cmp32(&mut self, o: CmpOp, x: Opnd, y: Opnd) -> Cc {
        self.clobber(A);
        self.clobber16(HL);
        let r = match o {
            CmpOp::Eq | CmpOp::Ne => {
                let l = self.new_label("c");
                for k in 0..4u8 {
                    let s = self.byte_src32(y, k);
                    self.load_a_byte_keep(x, k);
                    self.e(Mn::Cp, vec![s]);
                    if k < 3 {
                        self.e(Mn::Jr, vec![cc(Cc::Nz), lab(&l)]);
                    }
                }
                self.label(&l);
                ucc(o)
            }
            _ => {
                // HL steps through y's bytes (inc hl keeps the flags).
                let static_y = matches!(y, Opnd::V(v) if matches!(self.home[v.0 as usize], Some(Home::Static(_))));
                for k in 0..4u8 {
                    let s = if static_y && k > 0 {
                        self.e(Mn::Inc, vec![rr(HL)]);
                        ind(HL)
                    } else {
                        self.byte_src32(y, k)
                    };
                    self.load_a_byte_keep(x, k);
                    self.e(if k == 0 { Mn::Sub } else { Mn::Sbc }, if k == 0 { vec![s] } else { vec![r(A), s] });
                }
                if o.is_signed() { self.sv().then_signed(o) } else { ucc(o) }
            }
        };
        self.forget(RegSet::parse("A HL").unwrap());
        r
    }

    // ------------------------------------------------------------ casts

    fn cast(&mut self, v: Value, o: CastOp, x: Value) {
        let (wv, wx) = (self.w(v), self.w(x));
        let tx = self.f.ty(x);
        let tv = self.f.ty(v);
        match (wv, wx) {
            (1, 1) => {
                self.load8(A, x);
                self.overwrite(A);
                if o == CastOp::Sext && tx == Ty::I1 {
                    self.e(Mn::Neg, vec![]);
                } else if tv == Ty::I1 && tx != Ty::I1 {
                    self.e(Mn::And, vec![n(1)]);
                }
                self.def8(v, A);
            }
            (2, 2) => {
                self.load16(HL, x);
                self.overwrite16(HL);
                self.def16(v, HL);
            }
            (2, 1) => {
                if o == CastOp::Sext && tx == Ty::I1 {
                    self.load8(A, x);
                    self.overwrite(A);
                    self.clobber16(HL);
                    self.e(Mn::Neg, vec![]);
                    self.e(Mn::Ld, vec![r(L), r(A)]);
                    self.e(Mn::Ld, vec![r(H), r(A)]);
                    self.regs[A.idx()] = Reg::Empty;
                } else {
                    self.load_ext16(HL, x, o == CastOp::Sext);
                }
                self.def16(v, HL);
            }
            (1, _) => {
                // Truncate: the low byte.
                if wx == 2 {
                    if let Some(p) = self.find16(x) {
                        let lo = p.halves().1;
                        self.clobber(A);
                        self.e(Mn::Ld, vec![r(A), r(lo)]);
                    } else {
                        self.load_byte(A, x, 0);
                        self.overwrite(A);
                    }
                } else {
                    let ox = self.opnd(x);
                    self.load_a_byte(ox, 0);
                }
                if tv == Ty::I1 {
                    self.e(Mn::And, vec![n(1)]);
                }
                self.def8(v, A);
            }
            (2, 4) => {
                let ox = self.opnd(x);
                self.load_word(HL, ox, 0);
                self.def16(v, HL);
            }
            (4, 1) | (4, 2) => {
                self.home_of(v);
                let signed = o == CastOp::Sext;
                if wx == 1 && signed && tx == Ty::I1 {
                    self.load8(A, x);
                    self.overwrite(A);
                    self.clobber16(HL);
                    self.e(Mn::Neg, vec![]);
                    self.e(Mn::Ld, vec![r(L), r(A)]);
                    self.e(Mn::Ld, vec![r(H), r(A)]);
                } else {
                    self.load_ext16(HL, x, signed);
                    self.lock16(HL);
                }
                self.store_word(HL, v, 0);
                self.locked = 0;
                if signed {
                    self.clobber(A);
                    self.e(Mn::Ld, vec![r(A), r(H)]);
                    self.e(Mn::Rla, vec![]);
                    self.e(Mn::Sbc, vec![r(A), r(A)]);
                    self.overwrite16(HL);
                    self.e(Mn::Ld, vec![r(L), r(A)]);
                    self.e(Mn::Ld, vec![r(H), r(A)]);
                    self.regs[A.idx()] = Reg::Empty;
                } else {
                    self.overwrite16(HL);
                    self.e(Mn::Ld, vec![rr(HL), n(0)]);
                }
                self.store_word(HL, v, 1);
                self.forget(RegSet::parse("HL").unwrap());
                self.mark_home(v);
            }
            (4, 4) => {
                self.home_of(v);
                let ox = self.opnd(x);
                self.copy32(v, ox);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ select

    fn select(&mut self, v: Value, c: Value, a: Value, b: Value) {
        match self.w(v) {
            1 => {
                // a and b into scratch registers, then the condition.
                let ra = if self.num(a).is_some() { None } else { Some(self.reg_for8(a)) };
                let rb = if self.num(b).is_some() { None } else { Some(self.reg_for8(b)) };
                let k = self.cond_of(c);
                self.overwrite(A);
                let l = self.new_label("s");
                let src = |g: &Self, x: Value, rx: Option<R8>| match rx {
                    Some(x) => r(x),
                    None => n(g.num(x).unwrap() as i64 & 0xFF),
                };
                let sa = src(self, a, ra);
                let sb = src(self, b, rb);
                self.e(Mn::Ld, vec![r(A), sa]);
                let mn = if k.jr_ok() { Mn::Jr } else { Mn::Jp };
                self.e(mn, vec![cc(k), lab(&l)]);
                self.e(Mn::Ld, vec![r(A), sb]);
                self.label(&l);
                self.def8(v, A);
            }
            2 => {
                self.hl_de(a, b);
                let k = self.cond_of(c);
                self.overwrite16(HL);
                self.overwrite16(DE);
                let l = self.new_label("s");
                let mn = if k.jr_ok() { Mn::Jr } else { Mn::Jp };
                self.e(mn, vec![cc(k), lab(&l)]);
                self.e(Mn::Ex, vec![rr(DE), rr(HL)]);
                self.label(&l);
                self.def16(v, HL);
            }
            4 => {
                self.home_of(v);
                let (oa, ob) = (self.opnd(a), self.opnd(b));
                let k = self.cond_of(c);
                self.clobber16(HL);
                let (le, lend) = (self.new_label("s"), self.new_label("s"));
                self.e(Mn::Jp, vec![cc(k.inverse()), lab(&le)]);
                self.copy32(v, oa);
                self.e(Mn::Jp, vec![lab(&lend)]);
                self.label(&le);
                self.copy32(v, ob);
                self.label(&lend);
                self.mark_home(v);
            }
            _ => {}
        }
    }

    /// Put an 8-bit value in some register other than A, locked.
    fn reg_for8(&mut self, v: Value) -> R8 {
        if let Some(x) = self.find8(v, 0, Some(A)) {
            self.lock(x);
            return x;
        }
        let x = self.free8(&[B, C, D, E, H, L]);
        self.load8(x, v);
        self.lock(x);
        x
    }

    // ------------------------------------------------------------ memory

    fn addr_mode(&self, p: Value) -> AddrMode {
        match self.rm(p) {
            Some(Remat::Sym(i)) => AddrMode::Abs(i.clone()),
            Some(Remat::Num(x)) => AddrMode::Abs(Imm::num(*x as i32)),
            Some(Remat::Frame(d)) if (-128..=120).contains(d) => AddrMode::Idx(R16::IX, *d as i16),
            Some(Remat::Iy(d)) if (-128..=124).contains(d) => AddrMode::Idx(R16::IY, *d as i16),
            _ => AddrMode::Ptr,
        }
    }

    fn load(&mut self, v: Value, p: Value) {
        let w = self.w(v);
        match self.addr_mode(p) {
            AddrMode::Abs(i) => match w {
                1 => {
                    self.clobber(A);
                    self.e(Mn::Ld, vec![r(A), Op::Mem(i)]);
                    self.def8(v, A);
                }
                2 => {
                    self.clobber16(HL);
                    self.e(Mn::Ld, vec![rr(HL), Op::Mem(i)]);
                    self.def16(v, HL);
                }
                _ => {
                    self.home_of(v);
                    self.clobber16(HL);
                    for k in 0..2 {
                        self.e(Mn::Ld, vec![rr(HL), Op::Mem(Imm { sym: i.sym.clone(), off: i.off + 2 * k })]);
                        self.store_word(HL, v, k as u8);
                    }
                    self.forget(RegSet::parse("HL").unwrap());
                    self.mark_home(v);
                }
            },
            AddrMode::Idx(xr, d) => match w {
                1 => {
                    self.clobber(A);
                    self.e(Mn::Ld, vec![r(A), Op::Idx(xr, d)]);
                    self.def8(v, A);
                }
                2 => {
                    self.clobber16(HL);
                    self.e(Mn::Ld, vec![r(L), Op::Idx(xr, d)]);
                    self.e(Mn::Ld, vec![r(H), Op::Idx(xr, d + 1)]);
                    self.def16(v, HL);
                }
                _ => {
                    self.home_of(v);
                    self.clobber(A);
                    for k in 0..4u8 {
                        self.e(Mn::Ld, vec![r(A), Op::Idx(xr, d + k as i16)]);
                        self.store_a_byte(v, k);
                    }
                    self.mark_home(v);
                }
            },
            AddrMode::Ptr => {
                // A byte through DE or BC when the pointer is there, or
                // when HL holds something still needed and they do not
                // (or theirs is needed later).
                let q = self.find16(p).or_else(|| self.spare_pair()).or_else(|| if w == 1 { self.byte_access_pair() } else { None });
                if w == 1
                    && let Some(q) = q.filter(|q| *q != HL)
                {
                    self.load16(q, p);
                    self.lock16(q);
                    self.clobber(A);
                    self.e(Mn::Ld, vec![r(A), ind(q)]);
                    self.locked = 0;
                    self.def8(v, A);
                    return;
                }
                self.load16(HL, p);
                self.lock16(HL);
                match w {
                    1 => {
                        self.clobber(A);
                        self.e(Mn::Ld, vec![r(A), ind(HL)]);
                        self.def8(v, A);
                    }
                    2 => {
                        self.clobber(A);
                        self.overwrite16(HL);
                        self.e(Mn::Ld, vec![r(A), ind(HL)]);
                        self.e(Mn::Inc, vec![rr(HL)]);
                        self.e(Mn::Ld, vec![r(H), ind(HL)]);
                        self.e(Mn::Ld, vec![r(L), r(A)]);
                        self.def16(v, HL);
                        self.set(A, Reg::Byte(v, 0));
                    }
                    _ => {
                        let h = self.home_of(v);
                        match h {
                            Home::Static(_) => {
                                self.clobber16(DE);
                                self.clobber16(BC);
                                self.overwrite16(HL);
                                let i = self.himm(h, 0);
                                self.e(Mn::Ld, vec![rr(DE), Op::Imm(i)]);
                                self.e(Mn::Ld, vec![rr(BC), n(4)]);
                                self.e(Mn::Ldi, vec![]);
                                self.e(Mn::Ldi, vec![]);
                                self.e(Mn::Ldi, vec![]);
                                self.e(Mn::Ldi, vec![]);
                                self.forget(RegSet::parse("BC DE HL").unwrap());
                            }
                            Home::Ix(_) => {
                                self.clobber(A);
                                self.overwrite16(HL);
                                for k in 0..4u8 {
                                    self.e(Mn::Ld, vec![r(A), ind(HL)]);
                                    self.store_a_byte(v, k);
                                    if k < 3 {
                                        self.e(Mn::Inc, vec![rr(HL)]);
                                    }
                                }
                                self.forget(RegSet::parse("A HL").unwrap());
                            }
                        }
                        self.mark_home(v);
                    }
                }
            }
        }
    }

    /// Register allocation round 2 (`chain-walk`): is the next instruction
    /// `p + c` (1 <= c <= 4) and the last use of `p`? A word store through
    /// `p` in HL then leaves HL at `p + 1`, and `p + c` is `inc hl` from
    /// there: `p` need not be copied to another pair first (`ptr-chain`
    /// makes `p + 20` after a store to `p + 18` such an instruction).
    fn walk_next(&self, p: Value) -> bool {
        if !self.o.next.chain_walk || !self.s2() || self.remaining[p.0 as usize] != 1 || self.live_out_cur.has(p) || self.rm(p).is_some() {
            return false;
        }
        let blk = self.f.block(self.cur_block);
        let Some(nx) = blk.insts[self.cur_inst + 1..].iter().find(|i| !i.op.is_debug() && !matches!(i.op, IOp::Const(_) | IOp::Addr(..))) else { return false };
        match nx.op {
            IOp::Bin(BinOp::Add, a, c) | IOp::PtrAdd(a, c) if a == p && self.w(p) == 2 => self.num(c).is_some_and(|c| (1..=4).contains(&(c & 0xFFFF))),
            _ => false,
        }
    }

    fn store(&mut self, p: Value, x: Value) {
        let w = self.w(x);
        match self.addr_mode(p) {
            AddrMode::Abs(i) => match w {
                1 => {
                    self.load8(A, x);
                    self.e(Mn::Ld, vec![Op::Mem(i), r(A)]);
                }
                2 => {
                    let q = self.find16(x).unwrap_or(HL);
                    self.load16(q, x);
                    self.e(Mn::Ld, vec![Op::Mem(i), rr(q)]);
                }
                _ => {
                    let ox = self.opnd(x);
                    for k in 0..2 {
                        self.load_word(HL, ox, k as u8);
                        self.e(Mn::Ld, vec![Op::Mem(Imm { sym: i.sym.clone(), off: i.off + 2 * k }), rr(HL)]);
                    }
                    self.forget(RegSet::parse("HL").unwrap());
                }
            },
            AddrMode::Idx(xr, d) => match w {
                1 => {
                    let s = match self.num(x) {
                        Some(c) => n(c as i64 & 0xFF),
                        None => {
                            let q = self.find8(x, 0, None).unwrap_or(A);
                            self.load8(q, x);
                            r(q)
                        }
                    };
                    self.e(Mn::Ld, vec![Op::Idx(xr, d), s]);
                }
                2 => {
                    if let Some(c) = self.num(x) {
                        self.e(Mn::Ld, vec![Op::Idx(xr, d), n(c as i64 & 0xFF)]);
                        self.e(Mn::Ld, vec![Op::Idx(xr, d + 1), n((c >> 8) as i64 & 0xFF)]);
                    } else {
                        let q = self.find16(x).unwrap_or(HL);
                        self.load16(q, x);
                        let (qh, ql) = q.halves();
                        self.e(Mn::Ld, vec![Op::Idx(xr, d), r(ql)]);
                        self.e(Mn::Ld, vec![Op::Idx(xr, d + 1), r(qh)]);
                    }
                }
                _ => {
                    let ox = self.opnd(x);
                    self.clobber(A);
                    for k in 0..4u8 {
                        self.load_a_byte_keep(ox, k);
                        self.e(Mn::Ld, vec![Op::Idx(xr, d + k as i16), r(A)]);
                    }
                    self.forget(RegSet::parse("A").unwrap());
                }
            },
            AddrMode::Ptr => {
                let q = self.find16(p).or_else(|| self.spare_pair()).or_else(|| if w == 1 { self.byte_access_pair() } else { None });
                if w == 1
                    && self.num(x).is_none()
                    && let Some(q) = q.filter(|q| *q != HL)
                {
                    self.load16(q, p);
                    self.lock16(q);
                    self.load8(A, x);
                    self.e(Mn::Ld, vec![ind(q), r(A)]);
                    self.locked = 0;
                    return;
                }
                // A word in HL stored through another pair: move it to DE
                // first rather than spilling it to make room for the
                // address.
                if w == 2 && self.num(x).is_none() && self.pair_holds(HL, x) && !self.pair_holds(HL, p) {
                    if self.pair_holds(DE, p) && [D, E, H, L].iter().all(|y| !self.is_locked(*y)) {
                        self.e(Mn::Ex, vec![rr(DE), rr(HL)]);
                        self.regs.swap(D.idx(), H.idx());
                        self.regs.swap(E.idx(), L.idx());
                    } else if !self.is_locked(D) && !self.is_locked(E) && !self.pair_holds(DE, x) {
                        self.clobber16(DE);
                        self.e(Mn::Ld, vec![r(D), r(H)]);
                        self.e(Mn::Ld, vec![r(E), r(L)]);
                        self.set16(DE, x);
                    }
                }
                self.load16(HL, p);
                self.lock16(HL);
                match w {
                    1 => {
                        let s = match self.num(x) {
                            Some(c) => n(c as i64 & 0xFF),
                            None => {
                                let q = match self.find8(x, 0, None) {
                                    Some(q) if q != H && q != L => q,
                                    _ => {
                                        self.load8(A, x);
                                        A
                                    }
                                };
                                r(q)
                            }
                        };
                        self.e(Mn::Ld, vec![ind(HL), s]);
                    }
                    2 => {
                        let (sh, sl) = match self.num(x) {
                            Some(c) => (n((c >> 8) as i64 & 0xFF), n(c as i64 & 0xFF)),
                            None => {
                                let q = match self.find16(x) {
                                    Some(q) if q != HL => q,
                                    _ => {
                                        self.load16(DE, x);
                                        DE
                                    }
                                };
                                let (qh, ql) = q.halves();
                                (r(qh), r(ql))
                            }
                        };
                        // (`chain-walk`: the address's last use is the next
                        // instruction, `p + c`: reached from the walked HL)
                        let walk = self.walk_next(p);
                        if walk {
                            self.walk_skip = Some(p);
                        }
                        self.overwrite16(HL);
                        self.walk_skip = None;
                        self.e(Mn::Ld, vec![ind(HL), sl]);
                        self.e(Mn::Inc, vec![rr(HL)]);
                        self.e(Mn::Ld, vec![ind(HL), sh]);
                        if walk {
                            self.walk = Some((p, 1));
                        }
                    }
                    _ => {
                        let ox = self.opnd(x);
                        let h = match ox {
                            Opnd::V(xv) => self.home[xv.0 as usize],
                            Opnd::N(_) => None,
                        };
                        match (ox, h) {
                            (Opnd::V(_), Some(Home::Static(_))) => {
                                self.clobber16(DE);
                                self.clobber16(BC);
                                self.overwrite16(HL);
                                self.e(Mn::Ex, vec![rr(DE), rr(HL)]);
                                let i = self.himm(h.unwrap(), 0);
                                self.e(Mn::Ld, vec![rr(HL), Op::Imm(i)]);
                                self.e(Mn::Ld, vec![rr(BC), n(4)]);
                                for _ in 0..4 {
                                    self.e(Mn::Ldi, vec![]);
                                }
                                self.forget(RegSet::parse("BC DE HL").unwrap());
                            }
                            _ => {
                                self.clobber(A);
                                self.overwrite16(HL);
                                for k in 0..4u8 {
                                    self.load_a_byte_keep(ox, k);
                                    self.e(Mn::Ld, vec![ind(HL), r(A)]);
                                    if k < 3 {
                                        self.e(Mn::Inc, vec![rr(HL)]);
                                    }
                                }
                                self.forget(RegSet::parse("A HL").unwrap());
                            }
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ calls

    fn intrinsic(&mut self, v: Option<Value>, i: Intr, args: &[Value]) {
        match i {
            Intr::Halt => self.e(Mn::Halt, vec![]),
            Intr::Di => self.e(Mn::Di, vec![]),
            Intr::Ei => self.e(Mn::Ei, vec![]),
            Intr::In => {
                let p = args[0];
                if let Some(c) = self.num(p) {
                    self.clobber(A);
                    self.e(Mn::Ld, vec![r(A), n((c >> 8) as i64 & 0xFF)]);
                    self.e(Mn::In, vec![r(A), Op::Port(c as u8)]);
                } else {
                    self.load16(BC, p);
                    self.lock16(BC);
                    self.clobber(A);
                    self.e(Mn::In, vec![r(A), Op::PortC]);
                }
                if let Some(v) = v {
                    self.def8(v, A);
                } else {
                    self.regs[A.idx()] = Reg::Empty;
                }
            }
            Intr::Out => {
                let (p, x) = (args[0], args[1]);
                self.load16(BC, p);
                self.lock16(BC);
                let q = match self.find8(x, 0, None) {
                    Some(q) if q != B && q != C => q,
                    _ => {
                        self.load8(A, x);
                        A
                    }
                };
                self.e(Mn::Out, vec![Op::PortC, r(q)]);
            }
            Intr::MemCpy | Intr::MemSet => {
                let (name, signed) = if i == Intr::MemCpy { ("__zxc_memcpy", false) } else { ("__zxc_memset", false) };
                let clob = RegSet::parse("AF BC DE HL").unwrap();
                self.spill_regs(clob);
                let bump: Vec<Value> = args.to_vec();
                for a in &bump {
                    self.remaining[a.0 as usize] += 1;
                }
                self.load16(BC, args[2]);
                self.lock16(BC);
                self.load_ext16(DE, args[1], signed);
                self.lock16(DE);
                self.load16(HL, args[0]);
                self.lock16(HL);
                for a in &bump {
                    self.remaining[a.0 as usize] -= 1;
                }
                self.rt(name);
                self.locked = 0;
                self.forget(clob);
            }
        }
    }

    fn call(&mut self, res: Option<Value>, callee: &Callee, args: &[Value]) {
        // Contract of the callee.
        let mut ret_bool = false;
        let (contract, sym) = match callee {
            Callee::Direct(name) => {
                if let Some(e) = self.m.extern_(name)
                    && let Some(text) = &e.contract
                {
                    match zxc_contract::parse_one(text) {
                        Ok(c) => (c, e.symbol.clone()),
                        Err(msg) => {
                            self.err(format!("contract of {name}: {msg}"));
                            return;
                        }
                    }
                } else {
                    let Some(sig) = self.m.sig(name) else {
                        self.err(format!("call of unknown function {name}"));
                        return;
                    };
                    ret_bool = self.m.function(name).map_or_else(|| self.m.extern_(name).is_some_and(|e| e.ret_bool), |f| f.attrs.ret_bool);
                    let conv = self.m.function(name).map_or(CallConv::Default, |f| f.attrs.conv);
                    let sym = crate::symbol_of(self.m, name).unwrap_or_else(|| name.clone());
                    let mut c = conv_contract(name, conv, &sig.params, sig.ret);
                    // IPRA: what the compiled function really changes.
                    if conv == CallConv::Default
                        && let Some(set) = self.clob.and_then(|m| m.get(&sym))
                    {
                        c.clobbers = *set;
                    }
                    (c, sym)
                }
            }
            Callee::Indirect(_) => {
                let ps: Vec<Ty> = args.iter().map(|a| self.f.ty(*a)).collect();
                (abi_contract("(indirect)", &ps, res.map(|r| self.f.ty(r))), String::new())
            }
        };
        // Inputs, then a pointer for each output after the first (the
        // result): the registers are stored there after the call.
        let n_in = contract.inputs.len();
        let extra = contract.extra_outputs().to_vec();
        if n_in + extra.len() != args.len() {
            let more = if extra.is_empty() { String::new() } else { format!(" and {} output pointers", extra.len()) };
            self.err(format!("call of {}: {} arguments for {} inputs{more}", contract.name, args.len(), n_in));
            return;
        }
        let (args, out_ptrs) = args.split_at(n_in);
        let changed = contract.changed();
        // Boriel's conventions: bytes in the high half, the callee pops.
        let boriel = match callee {
            Callee::Direct(name) => self.m.function(name).is_some_and(|f| f.attrs.conv != CallConv::Default),
            Callee::Indirect(_) => false,
        };
        // IX and IY are the caller's: saved when the routine takes, gives
        // or changes them.
        let uses = |r: &str| {
            changed.contains_item(&format!("{r}H"))
                || changed.contains_item(&format!("{r}L"))
                || contract.inputs.iter().chain(&contract.outputs).any(|p| p.loc == CLoc::Reg16(r.into()))
        };
        let save_ix = uses("IX");
        let save_iy = uses("IY");
        let main = RegSet::MAIN;
        self.pins.clear();
        // Output pointers are used after the call: alive (and so spilled
        // from the registers the routine changes) across it.
        for p in out_ptrs {
            self.remaining[p.0 as usize] += 1;
        }
        // M12b `call-save`: values needed soon after the call pushed
        // across it instead of written back and read again.
        let outs_all: RegSet = contract.outputs.iter().fold(RegSet::EMPTY, |s, o| s | o.loc.regs());
        let inline_here = matches!(callee, Callee::Direct(_)) && !self.o.debug && self.o.inline_asm.iter().any(|ia| ia.symbol == sym);
        let simple = !boriel && out_ptrs.is_empty() && !save_ix && !save_iy && matches!(callee, Callee::Direct(_)) && !inline_here;
        let ins_all: RegSet = contract.inputs.iter().fold(RegSet::EMPTY, |s, i| s | i.loc.regs());
        let saves = if simple { self.saves_begin(changed & main, outs_all, ins_all, args) } else { Vec::new() };
        self.spill_regs(changed & main);
        // The routine changes these: no value may be moved there meanwhile.
        for x in ALL8 {
            if changed.contains_item(x.name()) {
                self.touched |= 1 << x.idx();
                self.doomed |= 1 << x.idx();
            }
        }
        // Keep arguments alive until they are in place (output pointers
        // until the results are stored).
        for a in args {
            self.remaining[a.0 as usize] += 1;
        }
        if let Callee::Indirect(p) = callee {
            self.remaining[p.0 as usize] += 1;
        }
        if save_ix {
            self.e(Mn::Push, vec![rr(R16::IX)]);
        }
        if save_iy {
            self.e(Mn::Push, vec![rr(R16::IY)]);
        }
        // Stack arguments, right to left.
        let mut pushed = 0i16;
        for (a, p) in args.iter().zip(&contract.inputs).rev() {
            if p.loc != CLoc::Stack {
                continue;
            }
            let a = *a;
            match self.w(a) {
                1 if boriel => {
                    self.load8(A, a);
                    self.e(Mn::Push, vec![rr(R16::AF)]);
                    pushed += 2;
                }
                1 => {
                    self.load8(L, a);
                    self.e(Mn::Push, vec![rr(HL)]);
                    pushed += 2;
                }
                2 => {
                    self.load16(HL, a);
                    self.e(Mn::Push, vec![rr(HL)]);
                    pushed += 2;
                }
                _ => {
                    let oa = self.opnd(a);
                    self.load_word(HL, oa, 1);
                    self.e(Mn::Push, vec![rr(HL)]);
                    self.load_word(HL, oa, 0);
                    self.e(Mn::Push, vec![rr(HL)]);
                    pushed += 4;
                }
            }
        }
        let ret_label = if let Callee::Indirect(p) = callee {
            let l = self.new_label("r");
            self.clobber16(HL);
            self.e(Mn::Ld, vec![rr(HL), Op::Imm(Imm::sym(&l, 0))]);
            self.e(Mn::Push, vec![rr(HL)]);
            self.load16(HL, *p);
            self.e(Mn::Push, vec![rr(HL)]);
            self.remaining[p.0 as usize] -= 1;
            Some(l)
        } else {
            None
        };
        // IX / IY arguments: pushed now, popped just before the call (the
        // other arguments may still be read through an IX frame).
        let mut index_args = Vec::new();
        for (a, p) in args.iter().zip(&contract.inputs) {
            if let CLoc::Reg16(x) = &p.loc
                && let Some(ix @ (R16::IX | R16::IY)) = R16::parse(x)
            {
                self.load16(HL, *a);
                self.e(Mn::Push, vec![rr(HL)]);
                index_args.push(ix);
            }
        }
        // Register arguments: BC, DE, HL targets first, A last.
        let is_index = |l: &CLoc| matches!(l, CLoc::Reg16(x) if x == "IX" || x == "IY");
        let mut order: Vec<usize> =
            (0..args.len()).filter(|&i| contract.inputs[i].loc != CLoc::Stack && !is_index(&contract.inputs[i].loc)).collect();
        order.sort_by_key(|&i| {
            let regs = contract.inputs[i].loc.regs();
            let in_place = self.in_place(args[i], &contract.inputs[i].loc);
            (!in_place, regs.contains_item("A"), regs.contains_item("H") || regs.contains_item("L"))
        });
        for &i in &order {
            let a = args[i];
            let loc = contract.inputs[i].loc.clone();
            self.arg_to(a, &loc);
        }
        for ix in index_args.into_iter().rev() {
            self.e(Mn::Pop, vec![rr(ix)]);
        }
        for a in args {
            self.remaining[a.0 as usize] -= 1;
        }
        // An argument still needed after the call, now only in registers
        // the routine changes (it was moved there, e.g. by `ex de,hl`):
        // written back first.
        for x in ALL8 {
            if !(changed & main).contains_item(x.name()) {
                continue;
            }
            if let Reg::Byte(v, _) = self.regs[x.idx()]
                && self.dirty(v)
                && self.live(v)
                && !self.saved.contains(&v)
            {
                let elsewhere = ALL8.iter().any(|y| *y != x && !(changed & main).contains_item(y.name()) && self.regs[y.idx()] == self.regs[x.idx()]);
                let safe = match self.w(v) {
                    2 => [HL, DE, BC].into_iter().any(|p| self.pair_holds(p, v)),
                    1 => x == A || self.ix || self.s2(),
                    _ => false,
                };
                if !elsewhere && safe {
                    self.spill(v);
                }
            }
        }
        // The call.
        let name = if sym.is_empty() { "(indirect)".to_string() } else { sym.clone() };
        if name.starts_with("__zxc_") {
            self.runtime.insert(name.clone());
        }
        let inline = if ret_label.is_none() && !self.o.debug { self.o.inline_asm.iter().find(|ia| ia.symbol == sym) } else { None };
        if let Some(ia) = inline {
            let site = self.inline_sites;
            self.inline_sites += 1;
            let local = |t: &str| format!(".ia{site}_{}", &t[1..]);
            for (item, src, line) in &ia.body {
                match item {
                    Item::Label(l) => self.label(&local(l)),
                    Item::Inst(i) => {
                        let mut ops = i.ops.clone();
                        for o in &mut ops {
                            if let Op::Label(t) = o
                                && t.starts_with('.')
                            {
                                *t = local(t);
                            }
                        }
                        self.events.push(Event::Inlined { callee: sym.clone(), site, src: *src, line: *line });
                        self.e(i.mn, ops);
                    }
                    _ => {}
                }
            }
        } else {
            self.events.push(Event::Call { callee: name.clone() });
        }
        match &ret_label {
            Some(l) => {
                self.e(Mn::Ret, vec![]);
                self.sp_off -= 4;
                self.locked = 0;
                let l = l.clone();
                self.label(&l);
            }
            None if inline.is_some() => {}
            None => {
                self.e(Mn::Call, vec![lab(&sym)]);
                // Nothing of the call on the stack (no stack arguments,
                // no IX/IY saved): followed by `ret` it may become `jp`.
                if pushed == 0 && !save_ix && !save_iy && saves.is_empty() {
                    self.lines.last_mut().unwrap().flags |= crate::peep::TAIL_OK;
                }
            }
        }
        self.locked = 0;
        self.forget(changed & main);
        self.saved.clear();
        self.saved_free.clear();
        self.flags = None;
        self.zf = None;
        // Caller pops the stack arguments (Boriel: the callee did).
        if boriel {
            self.sp_off += pushed;
        } else if pushed > 0 {
            let outs = outs_all;
            let pr = [BC, DE, HL].into_iter().find(|p| {
                let s = RegSet::parse_item(p.name()).unwrap();
                !outs.intersects(s) && changed.contains_item(p.name())
            });
            for _ in 0..pushed / 2 {
                match pr {
                    Some(p) => self.e(Mn::Pop, vec![rr(p)]),
                    None => {
                        self.e(Mn::Inc, vec![rr(R16::SP)]);
                        self.e(Mn::Inc, vec![rr(R16::SP)]);
                        self.sp_off -= 2;
                    }
                }
            }
        }
        self.saves_end(&saves);
        // Outputs in IX / IY move to a free main pair before IX / IY are
        // restored.
        let mut outputs = contract.outputs.clone();
        let mut taken: RegSet = outputs.iter().fold(RegSet::EMPTY, |s, o| s | o.loc.regs());
        for o in outputs.iter_mut() {
            let CLoc::Reg16(x) = &o.loc else { continue };
            let Some(ix @ (R16::IX | R16::IY)) = R16::parse(x) else { continue };
            let Some(p) = [HL, DE, BC].into_iter().find(|p| !taken.intersects(RegSet::parse_item(p.name()).unwrap())) else {
                self.err(format!("call of {}: no free register pair for the {} output", contract.name, ix.name()));
                return;
            };
            taken = taken | RegSet::parse_item(p.name()).unwrap();
            self.clobber16(p);
            self.e(Mn::Push, vec![rr(ix)]);
            self.e(Mn::Pop, vec![rr(p)]);
            o.loc = CLoc::Reg16(p.name().into());
        }
        if save_iy {
            self.e(Mn::Pop, vec![rr(R16::IY)]);
        }
        if save_ix {
            self.e(Mn::Pop, vec![rr(R16::IX)]);
        }
        // Further outputs wanted (pointer not a constant NULL): pushed now,
        // stored after the result is taken.
        let wanted: Vec<(zxc_contract::Param, Value)> =
            outputs.iter().skip(1).cloned().zip(out_ptrs.iter().copied()).filter(|(_, p)| self.num(*p) != Some(0)).collect();
        for (o, _) in wanted.iter().rev() {
            match &o.loc {
                CLoc::Reg8(x) => {
                    let pair = match x.as_str() {
                        "A" => R16::AF,
                        "B" | "C" => BC,
                        "D" | "E" => DE,
                        "H" | "L" => HL,
                        _ => {
                            self.err(format!("call of {}: output in {x} is not supported", contract.name));
                            return;
                        }
                    };
                    self.e(Mn::Push, vec![rr(pair)]);
                }
                CLoc::Reg16(x) => {
                    let p = R16::parse(x).unwrap_or(HL);
                    self.e(Mn::Push, vec![rr(p)]);
                }
                CLoc::Dehl | CLoc::Bcde => {
                    let (lo, hi) = if o.loc == CLoc::Dehl { (HL, DE) } else { (DE, BC) };
                    self.e(Mn::Push, vec![rr(hi)]);
                    self.e(Mn::Push, vec![rr(lo)]);
                }
                CLoc::Flag(_) => self.e(Mn::Push, vec![rr(R16::AF)]),
                l => {
                    self.err(format!("call of {}: output location {l} is not supported", contract.name));
                    return;
                }
            }
        }
        if let Some(v) = res {
            let Some(out) = outputs.first() else {
                self.err(format!("{} has no result", contract.name));
                return;
            };
            self.call_result(v, out, ret_bool, !wanted.is_empty());
        }
        // Store the further outputs.
        for (o, p) in &wanted {
            self.clobber16(DE);
            self.e(Mn::Pop, vec![rr(DE)]);
            self.lock16(DE);
            self.load16(HL, *p);
            self.unlock(D);
            self.unlock(E);
            self.clobber16(HL);
            match &o.loc {
                CLoc::Reg8(x) => {
                    let byte = if matches!(x.as_str(), "A" | "B" | "D" | "H") { D } else { E };
                    self.e(Mn::Ld, vec![Op::Ind(HL), r(byte)]);
                }
                CLoc::Reg16(_) => {
                    self.e(Mn::Ld, vec![Op::Ind(HL), r(E)]);
                    self.e(Mn::Inc, vec![rr(HL)]);
                    self.e(Mn::Ld, vec![Op::Ind(HL), r(D)]);
                }
                CLoc::Dehl | CLoc::Bcde => {
                    self.e(Mn::Ld, vec![Op::Ind(HL), r(E)]);
                    self.e(Mn::Inc, vec![rr(HL)]);
                    self.e(Mn::Ld, vec![Op::Ind(HL), r(D)]);
                    self.e(Mn::Inc, vec![rr(HL)]);
                    self.e(Mn::Pop, vec![rr(DE)]);
                    self.e(Mn::Ld, vec![Op::Ind(HL), r(E)]);
                    self.e(Mn::Inc, vec![rr(HL)]);
                    self.e(Mn::Ld, vec![Op::Ind(HL), r(D)]);
                }
                CLoc::Flag(c) => {
                    // The flags back (E = F), then 0 / 1 in A.
                    self.clobber(A);
                    self.e(Mn::Push, vec![rr(DE)]);
                    self.e(Mn::Pop, vec![rr(R16::AF)]);
                    let c = cond_cc(*c);
                    let l = self.new_label("c");
                    self.e(Mn::Ld, vec![r(A), n(0)]);
                    let mn = if c.inverse().jr_ok() { Mn::Jr } else { Mn::Jp };
                    self.e(mn, vec![cc(c.inverse()), lab(&l)]);
                    self.e(Mn::Inc, vec![r(A)]);
                    self.label(&l);
                    self.e(Mn::Ld, vec![Op::Ind(HL), r(A)]);
                    self.flags = None;
        self.zf = None;
                }
                _ => {}
            }
            self.forget(RegSet::parse_item("DE").unwrap() | RegSet::parse_item("HL").unwrap());
        }
        for p in out_ptrs {
            self.remaining[p.0 as usize] -= 1;
        }
    }

    /// `call-save`: plan and push the values to keep across a call (or a
    /// runtime helper) that changes `changed` and returns in `outs`;
    /// `args` are its arguments (their registers may still be written
    /// back while they are set up).
    fn saves_begin(&mut self, changed: RegSet, outs: RegSet, ins: RegSet, args: &[Value]) -> Vec<(R16, R16, Vec<(Value, Saved)>)> {
        if !self.call_save() || self.in_term {
            return Vec::new();
        }
        self.keep_in_preserved(changed, ins, args);
        let saves = self.plan_call_saves(changed, outs);
        for (p, _, vals) in &saves {
            self.e(Mn::Push, vec![rr(*p)]);
            for (v, _) in vals {
                self.saved.push(*v);
                if !args.contains(v) {
                    self.saved_free.push(*v);
                }
            }
        }
        saves
    }

    /// `call-save`: a value worth keeping across the call that sits in
    /// a register the callee changes is first moved to a spare register
    /// the callee keeps (its IPRA set) and is no input of the call: `ld
    /// d,h / ld e,l` (2 bytes, 8 T) instead of a push or a home store.
    fn keep_in_preserved(&mut self, changed: RegSet, ins: RegSet, args: &[Value]) {
        let byte = |x: R8| RegSet::parse_item(x.name()).unwrap();
        let ok = |g: &Self, y: R8| !changed.intersects(byte(y)) && !ins.intersects(byte(y)) && g.spare(y);
        for p in [HL, DE, BC] {
            let (h, l) = p.halves();
            if let Reg::Byte(v, 1) = self.regs[h.idx()]
                && self.w(v) == 2
                && self.pair_holds(p, v)
            {
                if changed.intersects(byte(h) | byte(l)) && self.worth_saving(v) {
                    let q = [DE, BC, HL].into_iter().find(|q| {
                        let (qh, ql) = q.halves();
                        *q != p && ok(self, qh) && ok(self, ql)
                    });
                    if let Some(q) = q {
                        let (qh, ql) = q.halves();
                        self.e(Mn::Ld, vec![r(qh), r(h)]);
                        self.e(Mn::Ld, vec![r(ql), r(l)]);
                        self.set16(q, v);
                        // (an argument stays where it is as well)
                        if !args.contains(&v) {
                            self.regs[h.idx()] = Reg::Empty;
                            self.regs[l.idx()] = Reg::Empty;
                        }
                    }
                }
                continue;
            }
            for x in [h, l] {
                self.keep_byte(x, changed, &ok, args);
            }
        }
        self.keep_byte(A, changed, &ok, args);
    }

    fn keep_byte(&mut self, x: R8, changed: RegSet, ok: &dyn Fn(&Self, R8) -> bool, args: &[Value]) {
        let Reg::Byte(v, 0) = self.regs[x.idx()] else { return };
        if self.w(v) != 1 || !changed.contains_item(x.name()) || !self.worth_saving(v) {
            return;
        }
        if let Some(y) = [B, C, D, E, H, L].into_iter().find(|y| *y != x && ok(self, *y)) {
            self.e(Mn::Ld, vec![r(y), r(x)]);
            self.regs[y.idx()] = Reg::Byte(v, 0);
            if !args.contains(&v) {
                self.regs[x.idx()] = Reg::Empty;
            }
        }
    }

    /// `call-save`: after the call (its registers forgotten), the pushed
    /// values back into the pairs the call left free (still not written
    /// back).
    fn saves_end(&mut self, saves: &[(R16, R16, Vec<(Value, Saved)>)]) {
        self.saved.clear();
        self.saved_free.clear();
        for (_, q, vals) in saves.iter().rev() {
            self.e(Mn::Pop, vec![rr(*q)]);
            let (qh, ql) = q.halves();
            for (v, k) in vals {
                match k {
                    Saved::Word => self.set16(*q, *v),
                    Saved::Hi => self.set(qh, Reg::Byte(*v, 0)),
                    Saved::Lo => self.set(ql, Reg::Byte(*v, 0)),
                }
            }
        }
    }

    /// M12b `call-save` (SDCC does the same): a dirty value in a
    /// register the call changes that is needed again soon after the call
    /// in this block (before another call or inline assembler), or that
    /// leaves the block in a register, is pushed across the call and
    /// popped into a pair the call leaves free, instead of written to its
    /// home and read back (`push` / `pop`: 2 bytes, 21 T; a home store and
    /// reload: 6-8 bytes, 32-40 T). Returns (pair pushed, pair popped
    /// into, the values and where they sit in it); at most one push per
    /// free pair, the pair itself preferred.
    fn plan_call_saves(&self, changed: RegSet, outs: RegSet) -> Vec<(R16, R16, Vec<(Value, Saved)>)> {
        let set = |p: R16| RegSet::parse_item(p.name()).unwrap();
        let mut free: Vec<R16> = [DE, BC, HL].into_iter().filter(|p| changed.contains_item(p.name()) && !outs.intersects(set(*p))).collect();
        let mut plan: Vec<(R16, Option<R16>, Vec<(Value, Saved)>)> = Vec::new();
        let mut taken: Vec<Value> = Vec::new();
        for p in [HL, DE, BC, R16::AF] {
            if !changed.contains_item(p.name()) || plan.len() >= free.len() {
                continue;
            }
            let mut vals = Vec::new();
            if p == R16::AF {
                if let Reg::Byte(v, 0) = self.regs[A.idx()]
                    && self.w(v) == 1
                    && !taken.contains(&v)
                    && self.worth_saving(v)
                {
                    vals.push((v, Saved::Hi));
                }
                if !vals.is_empty() {
                    taken.extend(vals.iter().map(|x| x.0));
                    plan.push((p, None, vals));
                }
                continue;
            }
            let (h, l) = p.halves();
            match (self.regs[h.idx()], self.w_of_reg(h)) {
                (Reg::Byte(v, 1), Some(2)) if self.pair_holds(p, v) => {
                    if !taken.contains(&v) && self.worth_saving(v) {
                        vals.push((v, Saved::Word));
                    }
                }
                _ => {
                    for (x, k) in [(h, Saved::Hi), (l, Saved::Lo)] {
                        if let Reg::Byte(v, 0) = self.regs[x.idx()]
                            && self.w(v) == 1
                            && !taken.contains(&v)
                            && !vals.iter().any(|(w, _)| *w == v)
                            && self.worth_saving(v)
                        {
                            vals.push((v, k));
                        }
                    }
                }
            }
            if vals.is_empty() {
                continue;
            }
            taken.extend(vals.iter().map(|x| x.0));
            plan.push((p, None, vals));
        }
        // Pop into the pair itself where it is free, else another.
        for e in plan.iter_mut() {
            if let Some(i) = free.iter().position(|q| *q == e.0) {
                e.1 = Some(free.remove(i));
            }
        }
        for e in plan.iter_mut() {
            if e.1.is_none() {
                e.1 = Some(free.remove(0));
            }
        }
        plan.into_iter().map(|(p, q, v)| (p, q.unwrap(), v)).collect()
    }

    /// The width of the value a register holds a byte of.
    fn w_of_reg(&self, x: R8) -> Option<u16> {
        match self.regs[x.idx()] {
            Reg::Byte(v, _) => Some(self.w(v)),
            _ => None,
        }
    }

    /// `call-save`: is `v` (dirty, live, in a register) worth pushing
    /// across the call being lowered?
    fn worth_saving(&self, v: Value) -> bool {
        if self.rm(v).is_some() || !self.dirty(v) || !self.live(v) || !matches!(self.w(v), 1 | 2) {
            return false;
        }
        let c = self.class[v.0 as usize] as usize;
        let out = self.live_out_cur.has(v);
        let reg_out = matches!(self.bloc[c], Some(Place::R8(_) | Place::R16(_)));
        if out && !reg_out {
            // written back at the block's end anyway
            return false;
        }
        let blk = self.f.block(self.cur_block);
        let reads = |u: &Value| *u == v || matches!(self.remat[u.0 as usize], Some(Remat::Byte { src, .. }) if src == v);
        // (`cold-calls`: in a rare block, across a run of calls too)
        let cold = self.cold.get(self.cur_block.0 as usize).copied().unwrap_or(false);
        for (n, i) in blk.insts.iter().skip(self.cur_inst + 1).filter(|i| !i.op.is_debug()).enumerate() {
            if i.op.uses().iter().any(reads) {
                return true;
            }
            if matches!(i.op, IOp::Asm(_)) || !cold && (n >= 6 || matches!(i.op, IOp::Call(..))) {
                return false;
            }
        }
        blk.term.uses().iter().any(reads) || out
    }

    /// Take a call's result from its location.
    fn call_result(&mut self, v: Value, out: &zxc_contract::Param, ret_bool: bool, more: bool) {
        match &out.loc {
            CLoc::Reg8(x) => {
                let x = R8::parse(x).unwrap_or(A);
                if self.w(v) == 2 {
                    self.clobber(H);
                    self.clobber(L);
                    self.e(Mn::Ld, vec![r(L), r(x)]);
                    self.e(Mn::Ld, vec![r(H), n(0)]);
                    self.def16(v, HL);
                } else {
                    self.def8(v, x);
                }
                if ret_bool {
                    self.flags = Some((v, Cc::Nz));
                }
            }
            CLoc::Reg16(p) => {
                let p = R16::parse(p).unwrap_or(HL);
                if self.w(v) == 1 {
                    self.def8(v, p.halves().1);
                } else {
                    self.def16(v, p);
                }
            }
            CLoc::Dehl | CLoc::Bcde => {
                let (lo, hi) = if out.loc == CLoc::Dehl { (HL, DE) } else { (DE, BC) };
                self.store_word(lo, v, 0);
                self.store_word(hi, v, 1);
                self.mark_home(v);
            }
            CLoc::Flag(c) => {
                let c = cond_cc(*c);
                self.flags = Some((v, c));
                // (stores of further outputs change the flags)
                if more || !self.fusable(v) {
                    self.materialize(v, c);
                }
            }
            l => self.err(format!("result location {l} is not supported")),
        }
    }

    fn in_place(&self, a: Value, loc: &CLoc) -> bool {
        match loc {
            CLoc::Reg8(x) => R8::parse(x).is_some_and(|x| self.holds(x, a, 0)),
            CLoc::Reg16(p) => R16::parse(p).is_some_and(|p| matches!(p, HL | DE | BC) && self.pair_holds(p, a)),
            _ => false,
        }
    }

    /// Load an argument into its location and lock it.
    fn arg_to(&mut self, a: Value, loc: &CLoc) {
        match loc {
            CLoc::Reg8(x) => {
                let Some(x) = R8::parse(x).filter(|x| !x.is_index_half()) else {
                    self.err(format!("argument in {x} is not supported in M1"));
                    return;
                };
                if self.w(a) == 1 {
                    self.load8(x, a);
                } else if self.w(a) == 2 {
                    self.load_byte(x, a, 0);
                } else {
                    let oa = self.opnd(a);
                    if x == A {
                        self.load_a_byte(oa, 0);
                    } else {
                        self.load_a_byte(oa, 0);
                        self.clobber(x);
                        self.e(Mn::Ld, vec![r(x), r(A)]);
                    }
                }
                self.lock(x);
            }
            CLoc::Reg16(p) => {
                let Some(p) = R16::parse(p).filter(|p| matches!(*p, HL | DE | BC)) else {
                    self.err(format!("argument in {p} is not supported in M1"));
                    return;
                };
                match self.w(a) {
                    1 => self.load_ext16(p, a, false),
                    2 => self.load16(p, a),
                    _ => {
                        let oa = self.opnd(a);
                        self.load_word(p, oa, 0);
                    }
                }
                self.lock16(p);
            }
            CLoc::Dehl | CLoc::Bcde => {
                let (lo, hi) = if *loc == CLoc::Dehl { (HL, DE) } else { (DE, BC) };
                let oa = self.opnd(a);
                if self.w(a) == 4 {
                    self.load_word(hi, oa, 1);
                    self.lock16(hi);
                    self.load_word(lo, oa, 0);
                    self.lock16(lo);
                } else {
                    self.err("32-bit argument location for a narrower value".into());
                }
            }
            l => self.err(format!("argument location {l} is not supported in M1")),
        }
    }

    // ------------------------------------------------------------ terminators

    fn term(&mut self, t: &Term) {
        // Values used later (outside this terminator) go home.
        let tu = t.uses();
        for u in &tu {
            self.remaining[u.0 as usize] -= 1;
        }
        self.spill_live(true);
        self.raw = true;
        match t {
            Term::Br(tg) => {
                self.edge(tg);
                if Some(tg.block) != self.next_block {
                    self.e(Mn::Jp, vec![lab(&blabel(tg.block))]);
                }
            }
            Term::CondBr(c, tt, te) => {
                let k = self.cond_of(*c);
                let (ct, ce) = (self.has_copies(tt), self.has_copies(te));
                let snap = self.regs;
                if !ct && !ce {
                    if Some(tt.block) == self.next_block {
                        self.e(Mn::Jp, vec![cc(k.inverse()), lab(&blabel(te.block))]);
                    } else {
                        self.e(Mn::Jp, vec![cc(k), lab(&blabel(tt.block))]);
                        if Some(te.block) != self.next_block {
                            self.e(Mn::Jp, vec![lab(&blabel(te.block))]);
                        }
                    }
                } else if !ct {
                    self.e(Mn::Jp, vec![cc(k), lab(&blabel(tt.block))]);
                    self.edge(te);
                    if Some(te.block) != self.next_block {
                        self.e(Mn::Jp, vec![lab(&blabel(te.block))]);
                    }
                } else if !ce {
                    self.e(Mn::Jp, vec![cc(k.inverse()), lab(&blabel(te.block))]);
                    self.edge(tt);
                    if Some(tt.block) != self.next_block {
                        self.e(Mn::Jp, vec![lab(&blabel(tt.block))]);
                    }
                } else {
                    let l = self.new_label("e");
                    self.e(Mn::Jp, vec![cc(k.inverse()), lab(&l)]);
                    self.edge(tt);
                    self.e(Mn::Jp, vec![lab(&blabel(tt.block))]);
                    self.label(&l);
                    self.regs = snap;
                    self.edge(te);
                    if Some(te.block) != self.next_block {
                        self.e(Mn::Jp, vec![lab(&blabel(te.block))]);
                    }
                }
            }
            Term::Switch(x, cases, def) => self.switch(*x, cases, def),
            Term::Ret(v) => {
                if let Some(v) = v {
                    match self.ret_abi() {
                        Some(CLoc::Reg8(_)) => {
                            self.load8(A, *v);
                            if self.f.attrs.ret_bool {
                                self.e(Mn::Or, vec![r(A)]);
                            }
                        }
                        Some(CLoc::Reg16(_)) => self.load16(HL, *v),
                        Some(CLoc::Dehl) => {
                            let ov = self.opnd(*v);
                            self.load_word(DE, ov, 1);
                            self.load_word(HL, ov, 0);
                        }
                        _ => {}
                    }
                }
                self.epilogue();
            }
            Term::Unreachable => {}
        }
        self.raw = false;
    }

    fn has_copies(&self, t: &Target) -> bool {
        if self.iy_entry_arg(t).is_some() {
            return true;
        }
        let params = &self.f.block(t.block).params;
        t.args.iter().zip(params).any(|(a, p)| a != p && !matches!(self.rm(*p), Some(Remat::Iy(_))) && !(self.same_home(*a, *p) && !self.dirty(*a)))
    }

    /// The home a pending copy reads (none: a constant, or a value only
    /// in a register).
    fn src_home(&self, s: CopySrc) -> Option<Home> {
        match s {
            CopySrc::Tmp(h, _) => Some(h),
            CopySrc::V(a) if self.rm(a).is_some() || self.dirty(a) => None,
            CopySrc::V(a) => self.home[a.0 as usize],
        }
    }

    /// Copy branch arguments into the target's parameter homes: a
    /// parallel copy, sequenced so that no home is overwritten before it
    /// is read (cycles go through a temporary). Works on homes: with
    /// coalescing, an argument may already be in its parameter's home.
    fn edge(&mut self, t: &Target) {
        self.iy_enter(t);
        let params = self.f.block(t.block).params.clone();
        let mut pending: Vec<(Value, CopySrc)> = t
            .args
            .iter()
            .zip(&params)
            .filter(|(a, p)| a != p && !matches!(self.rm(**p), Some(Remat::Iy(_))))
            .map(|(a, p)| (*p, CopySrc::V(*a)))
            .collect();
        for (p, _) in &pending {
            self.home_of(*p);
        }
        // Values in registers first (pairs, then A, then other bytes):
        // reading them needs no other register.
        pending.sort_by_key(|(_, a)| match a {
            CopySrc::V(a) if self.w(*a) == 2 && self.find16(*a).is_some() => 0,
            CopySrc::V(a) if self.w(*a) == 1 && self.holds(A, *a, 0) => 1,
            CopySrc::V(a) if self.w(*a) == 1 && self.find8(*a, 0, None).is_some() => 2,
            _ => 3,
        });
        let blocked = |g: &Self, i: usize, list: &[(Value, CopySrc)]| {
            let h = g.home[list[i].0.0 as usize];
            list.iter().enumerate().any(|(j, (_, a))| j != i && h.is_some() && g.src_home(*a) == h)
        };
        // A value only in a register whose copy has to wait goes to its own
        // home first (nothing live shares that home), so the register can
        // be reused meanwhile.
        loop {
            let mut changed = false;
            for i in 0..pending.len() {
                if let CopySrc::V(a) = pending[i].1
                    && self.rm(a).is_none()
                    && self.dirty(a)
                    && blocked(self, i, &pending)
                {
                    let w = self.w(a);
                    let h = self.home_of(a);
                    self.copy_value_to(h, w, CopySrc::V(a));
                    pending[i].1 = CopySrc::Tmp(h, w);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        while !pending.is_empty() {
            match (0..pending.len()).find(|&i| !blocked(self, i, &pending)) {
                Some(i) => {
                    let (p, a) = pending.remove(i);
                    self.copy_value(p, a);
                }
                None => {
                    // A cycle: save the first destination's content.
                    let p = pending[0].0;
                    let w = self.w(p);
                    let hp = self.home_of(p);
                    let h = self.alloc(w);
                    self.copy_value_to(h, w, CopySrc::Tmp(hp, w));
                    for e in pending.iter_mut() {
                        if self.src_home(e.1) == Some(hp) {
                            e.1 = CopySrc::Tmp(h, w);
                        }
                    }
                }
            }
        }
    }

    fn copy_value(&mut self, p: Value, a: CopySrc) {
        let h = self.home_of(p);
        let w = self.w(p);
        if let CopySrc::V(a) = a
            && self.same_home(a, p)
            && !self.dirty(a)
        {
            return;
        }
        self.copy_value_to(h, w, a);
    }

    /// Home `h` (width `w`) = `a` (no cache bookkeeping needed after:
    /// raw mode).
    fn copy_value_to(&mut self, h: Home, w: u16, a: CopySrc) {
        let a = match a {
            CopySrc::V(a) => a,
            CopySrc::Tmp(t, _) => {
                // From a temporary home.
                match w {
                    1 => {
                        self.clobber(A);
                        let o = self.hop(t, 0);
                        self.e(Mn::Ld, vec![r(A), o]);
                        let o = self.hop(h, 0);
                        self.e(Mn::Ld, vec![o, r(A)]);
                    }
                    _ => {
                        for k in 0..(w as i32 + 1) / 2 {
                            self.clobber16(HL);
                            match t {
                                Home::Static(_) => {
                                    let o = self.hop(t, 2 * k);
                                    self.e(Mn::Ld, vec![rr(HL), o]);
                                }
                                Home::Ix(_) => {
                                    let o = self.hop(t, 2 * k);
                                    self.e(Mn::Ld, vec![r(L), o]);
                                    let o = self.hop(t, 2 * k + 1);
                                    self.e(Mn::Ld, vec![r(H), o]);
                                }
                            }
                            self.store_pair_raw(HL, h, 2 * k);
                        }
                    }
                }
                self.regs[H.idx()] = Reg::Empty;
                self.regs[L.idx()] = Reg::Empty;
                self.regs[A.idx()] = Reg::Empty;
                return;
            }
        };
        match self.w(a) {
            1 => {
                if self.ix
                    && let Some(x) = self.find8(a, 0, None)
                {
                    let o = self.hop(h, 0);
                    self.e(Mn::Ld, vec![o, r(x)]);
                    return;
                }
                if let Some(c) = self.num(a)
                    && self.ix
                {
                    let o = self.hop(h, 0);
                    self.e(Mn::Ld, vec![o, n(c as i64 & 0xFF)]);
                    return;
                }
                self.load8(A, a);
                let o = self.hop(h, 0);
                self.e(Mn::Ld, vec![o, r(A)]);
            }
            2 => {
                let q = self.find16(a).unwrap_or(HL);
                self.load16(q, a);
                self.store_pair_raw(q, h, 0);
            }
            _ => {
                let oa = self.opnd(a);
                for k in 0..2u8 {
                    self.load_word(HL, oa, k);
                    self.store_pair_raw(HL, h, 2 * k as i32);
                }
                self.regs[H.idx()] = Reg::Empty;
                self.regs[L.idx()] = Reg::Empty;
            }
        }
    }

    fn switch(&mut self, x: Value, cases: &[(i64, Target)], def: &Target) {
        let w = self.w(x);
        let mut stubs: Vec<(String, &Target)> = Vec::new();
        let target = |g: &mut Self, t: &'_ Target| -> String {
            if g.has_copies(t) {
                g.new_label("e")
            } else {
                blabel(t.block)
            }
        };
        let ox = self.opnd(x);
        match w {
            1 => self.load8(A, x),
            2 => self.load16(HL, x),
            _ => {}
        }
        let snap = self.regs;
        for (k, t) in cases {
            let l = target(self, t);
            if l.starts_with(".e") {
                stubs.push((l.clone(), t));
            }
            let k = *k as u64;
            match w {
                1 => {
                    self.e(Mn::Cp, vec![n((k & 0xFF) as i64)]);
                    self.e(Mn::Jp, vec![cc(Cc::Z), lab(&l)]);
                }
                2 => {
                    let nx = self.new_label("n");
                    self.e(Mn::Ld, vec![r(A), r(L)]);
                    self.e(Mn::Cp, vec![n((k & 0xFF) as i64)]);
                    self.e(Mn::Jr, vec![cc(Cc::Nz), lab(&nx)]);
                    self.e(Mn::Ld, vec![r(A), r(H)]);
                    self.e(Mn::Cp, vec![n((k >> 8) as i64 & 0xFF)]);
                    self.e(Mn::Jp, vec![cc(Cc::Z), lab(&l)]);
                    self.label(&nx);
                }
                _ => {
                    let nx = self.new_label("n");
                    for b in 0..4u8 {
                        let s = self.byte_src32(Opnd::N(k), b);
                        self.load_a_byte_keep(ox, b);
                        self.e(Mn::Cp, vec![s]);
                        if b < 3 {
                            self.e(Mn::Jr, vec![cc(Cc::Nz), lab(&nx)]);
                        }
                    }
                    self.e(Mn::Jp, vec![cc(Cc::Z), lab(&l)]);
                    self.label(&nx);
                }
            }
        }
        let mut snap = snap;
        if w != 1 {
            snap[A.idx()] = Reg::Empty;
        }
        self.regs = snap;
        self.edge(def);
        if Some(def.block) != self.next_block || !stubs.is_empty() {
            self.e(Mn::Jp, vec![lab(&blabel(def.block))]);
        }
        for (l, t) in stubs {
            self.label(&l);
            self.regs = snap;
            self.edge(t);
            self.e(Mn::Jp, vec![lab(&blabel(t.block))]);
        }
    }
}

/// Liveness of every block (debug uses do not keep a value alive).
pub(crate) fn liveness(f: &Function, order: &[BlockId]) -> Liveness {
    let nv = f.vtypes.len();
    let nb = f.blocks.len();
    let mut gen_ = vec![VSet::new(nv); nb];
    let mut defs = vec![VSet::new(nv); nb];
    for &b in order {
        let bi = b.0 as usize;
        let blk = f.block(b);
        for p in &blk.params {
            defs[bi].set(*p);
        }
        for i in blk.insts.iter().filter(|i| !i.op.is_debug()) {
            for u in i.op.uses() {
                if !defs[bi].has(u) {
                    gen_[bi].set(u);
                }
            }
            if let Some(v) = i.res {
                defs[bi].set(v);
            }
        }
        for u in blk.term.uses() {
            if !defs[bi].has(u) {
                gen_[bi].set(u);
            }
        }
    }
    let mut live_in = vec![VSet::new(nv); nb];
    let mut live_out = vec![VSet::new(nv); nb];
    loop {
        let mut changed = false;
        for &b in order.iter().rev() {
            let bi = b.0 as usize;
            let mut out = VSet::new(nv);
            for s in f.block(b).term.successors() {
                out.union(&live_in[s.0 as usize]);
            }
            let inn = VSet((0..out.0.len()).map(|k| gen_[bi].0[k] | (out.0[k] & !defs[bi].0[k])).collect());
            if inn != live_in[bi] || out != live_out[bi] {
                live_in[bi] = inn;
                live_out[bi] = out;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    Liveness { live_in, live_out }
}

/// The binding of every source variable at every block entry: what all
/// predecessors agree on at their ends (else unknown).
fn bindings(f: &Function, order: &[BlockId]) -> Vec<Vec<(u32, Bind)>> {
    let nb = f.blocks.len();
    let preds = f.predecessors();
    let mut out: Vec<Option<Vec<(u32, Bind)>>> = vec![None; nb];
    let mut ins: Vec<Vec<(u32, Bind)>> = vec![Vec::new(); nb];
    let get = |m: &[(u32, Bind)], v: u32| m.iter().find(|(x, _)| *x == v).map_or(Bind::Undef, |(_, b)| *b);
    for _ in 0..nb + 2 {
        let mut changed = false;
        for (k, &b) in order.iter().enumerate() {
            let bi = b.0 as usize;
            let inm: Vec<(u32, Bind)> = if k == 0 {
                Vec::new()
            } else {
                let known: Vec<&Vec<(u32, Bind)>> = preds[bi].iter().filter_map(|p| out[p.0 as usize].as_ref()).collect();
                let mut vars: Vec<u32> = known.iter().flat_map(|m| m.iter().map(|(v, _)| *v)).collect();
                vars.sort();
                vars.dedup();
                vars.into_iter()
                    .filter_map(|v| {
                        let mut it = known.iter().map(|m| get(m, v));
                        let first = it.next().unwrap_or(Bind::Undef);
                        let b = if it.all(|x| x == first) { first } else { Bind::Undef };
                        (b != Bind::Undef).then_some((v, b))
                    })
                    .collect()
            };
            let mut o = inm.clone();
            for i in &f.block(b).insts {
                if let IOp::DbgValue(var, dv) = &i.op {
                    o.retain(|(x, _)| *x != var.0);
                    let b = match dv {
                        DbgVal::Value(v) => Bind::V(*v),
                        DbgVal::Const(c) => Bind::K(*c),
                        DbgVal::Undef => Bind::Undef,
                    };
                    o.push((var.0, b));
                }
            }
            o.sort_by_key(|(v, _)| *v);
            if out[bi].as_ref() != Some(&o) {
                out[bi] = Some(o);
                changed = true;
            }
            ins[bi] = inm;
        }
        if !changed {
            break;
        }
    }
    ins
}

trait SignedCc {
    fn then_signed(self, o: CmpOp) -> Cc;
}

impl SignedCc for Cc {
    /// For signed orderings after `sv()` (M = less): Sge -> P.
    fn then_signed(self, o: CmpOp) -> Cc {
        if self == Cc::M && o == CmpOp::Sge { Cc::P } else { self }
    }
}

/// Condition for an unsigned/equality compare after `cp`/`sub`.
fn ucc(o: CmpOp) -> Cc {
    match o {
        CmpOp::Eq => Cc::Z,
        CmpOp::Ne => Cc::Nz,
        CmpOp::Ult => Cc::C,
        CmpOp::Uge => Cc::Nc,
        CmpOp::Slt => Cc::M,
        CmpOp::Sge => Cc::P,
        _ => Cc::Z,
    }
}

fn cond_cc(c: zxc_contract::Cond) -> Cc {
    use zxc_contract::Cond as K;
    match c {
        K::Nz => Cc::Nz,
        K::Z => Cc::Z,
        K::Nc => Cc::Nc,
        K::C => Cc::C,
        K::Po => Cc::Po,
        K::Pe => Cc::Pe,
        K::P => Cc::P,
        K::M => Cc::M,
    }
}

fn width_of(t: Ty) -> Width {
    match t {
        Ty::I1 | Ty::I8 => Width::W8,
        Ty::I16 | Ty::Ptr => Width::W16,
        _ => Width::W32,
    }
}

/// Where a function of this convention takes its arguments.
fn conv_arg_locs(conv: CallConv, params: &[Ty]) -> Vec<CLoc> {
    let ws: Vec<Width> = params.iter().map(|t| width_of(*t)).collect();
    match conv {
        CallConv::Default => zxc_contract::default_arg_locs(&ws),
        CallConv::Stdcall => vec![CLoc::Stack; ws.len()],
        CallConv::Fastcall => ws
            .iter()
            .enumerate()
            .map(|(i, w)| if i == 0 { zxc_contract::default_arg_locs(&[*w]).remove(0) } else { CLoc::Stack })
            .collect(),
    }
}

/// The default-ABI contract for a signature.
fn abi_contract(name: &str, params: &[Ty], ret: Option<Ty>) -> Contract {
    conv_contract(name, CallConv::Default, params, ret)
}

/// The contract of a compiled function of a calling convention.
fn conv_contract(name: &str, conv: CallConv, params: &[Ty], ret: Option<Ty>) -> Contract {
    let mut c = Contract::new(name);
    for (i, l) in conv_arg_locs(conv, params).into_iter().enumerate() {
        c.inputs.push(zxc_contract::Param { loc: l, name: format!("a{i}"), ty: zxc_contract::CType::U16 });
    }
    if let Some(t) = ret {
        c.outputs.push(zxc_contract::Param {
            loc: zxc_contract::default_ret_loc(width_of(t)),
            name: "r".into(),
            ty: zxc_contract::CType::U16,
        });
    }
    c.clobbers = RegSet::parse("AF BC DE HL alt").unwrap();
    c
}

pub(crate) fn blabel(b: BlockId) -> String {
    format!(".b{}", b.0)
}

/// Branch relaxation: `jp` to a near label in the same function becomes
/// `jr` (smaller; JR's 12/7 T against JP's 10/10 T), repeated until
/// nothing changes (code only shrinks, so earlier choices stay valid).
/// Jumps to the next line are removed.
pub(crate) fn relax(lines: &mut Vec<AsmLine>) {
    // Drop "jp L" right before "L:".
    let mut i = 0;
    while i + 1 < lines.len() {
        let drop = match (&lines[i].item, &lines[i + 1].item) {
            (Item::Inst(MInst { mn: Mn::Jp, ops }), Item::Label(l)) => matches!(ops.as_slice(), [Op::Label(t)] if t == l),
            _ => false,
        };
        if drop && lines[i].events.is_empty() && lines[i].flags == 0 {
            lines.remove(i);
        } else {
            i += 1;
        }
    }
    loop {
        let mut pos = Vec::with_capacity(lines.len());
        let mut at = 0i32;
        let mut labels = std::collections::HashMap::new();
        let mut global = String::new();
        for l in lines.iter() {
            pos.push(at);
            match &l.item {
                Item::Inst(i) => at += i.cost().bytes as i32,
                // Unknown size: never relax a jump across inline asm.
                Item::Asm(_) => at += 256,
                Item::Label(s) => {
                    if s.starts_with('.') {
                        labels.insert(format!("{global}{s}"), at);
                    } else {
                        global = s.clone();
                        labels.insert(s.clone(), at);
                    }
                }
                _ => {}
            }
        }
        let mut changed = false;
        let mut global = String::new();
        for (k, l) in lines.iter_mut().enumerate() {
            match &mut l.item {
                Item::Label(s) if !s.starts_with('.') => global = s.clone(),
                Item::Inst(i) if i.mn == Mn::Jp => {
                    let (c, t) = match i.ops.as_slice() {
                        [Op::Label(t)] => (None, t.clone()),
                        [Op::Cond(c), Op::Label(t)] => (Some(*c), t.clone()),
                        _ => continue,
                    };
                    if c.is_some_and(|c| !c.jr_ok()) || !t.starts_with('.') {
                        continue;
                    }
                    let Some(&dest) = labels.get(&format!("{global}{t}")) else { continue };
                    let rel = dest - (pos[k] + 2);
                    if (-128..=127).contains(&rel) {
                        i.mn = Mn::Jr;
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if !changed {
            break;
        }
    }
}
