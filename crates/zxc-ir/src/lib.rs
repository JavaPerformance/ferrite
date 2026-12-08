//! The Ferrite compilers' intermediate representation: typed SSA with block
//! parameters (no phi nodes), one function = a control-flow graph of basic
//! blocks. See docs/compilers/DESIGN.md section 3.
//!
//! * Types: `i1` (comparison results), `i8`, `i16`, `i32`, `f40` (the ROM's
//!   5-byte float; reserved, no operations yet), `ptr` (16-bit address).
//!   Signedness is on operations (`sdiv`/`udiv`, `slt`/`ult`,
//!   `sext`/`zext`). Aggregates live only in memory (slots and globals).
//! * Every instruction carries a source location ([`Loc`]) and a lexical
//!   scope; `dbg.declare` / `dbg.value` track source variables, `stmt`
//!   marks the start of a source statement (section 7).
//! * Integer arithmetic wraps. Division by zero is defined (no trap):
//!   `udiv x,0` = all ones, `urem x,0` = x, `sdiv x,0` = -1 (x >= 0) or 1
//!   (x < 0), `srem x,0` = x; `sdiv MIN,-1` = MIN, `srem MIN,-1` = 0. Shift
//!   counts are unsigned; counts >= the width give 0 (`shl`, `lshr`) or the
//!   sign (`ashr`). The Z80 runtime implements exactly these rules.
//!
//! Modules: [`print`]/[`parse`] (text form), [`verify`], [`interp`] (the
//! reference interpreter), [`passes`] (mem2reg, simplification, debugify,
//! call graph).

#![forbid(unsafe_code)]

pub mod interp;
pub mod link;
pub mod parse;
pub mod passes;
pub mod print;
pub mod verify;

use std::fmt;

pub use zxc_debug::{Lang, Type as DbgType, TypeId};

/// A value type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ty {
    I1,
    I8,
    I16,
    I32,
    F40,
    Ptr,
}

impl Ty {
    /// Size in memory (an `i1` is stored as a byte).
    pub fn bytes(self) -> u16 {
        match self {
            Ty::I1 | Ty::I8 => 1,
            Ty::I16 | Ty::Ptr => 2,
            Ty::I32 => 4,
            Ty::F40 => 5,
        }
    }

    pub fn bits(self) -> u32 {
        match self {
            Ty::I1 => 1,
            Ty::I8 => 8,
            Ty::I16 | Ty::Ptr => 16,
            Ty::I32 => 32,
            Ty::F40 => 40,
        }
    }

    pub fn mask(self) -> u64 {
        (1u64 << self.bits()) - 1
    }

    pub fn is_int(self) -> bool {
        matches!(self, Ty::I1 | Ty::I8 | Ty::I16 | Ty::I32)
    }

    pub fn name(self) -> &'static str {
        match self {
            Ty::I1 => "i1",
            Ty::I8 => "i8",
            Ty::I16 => "i16",
            Ty::I32 => "i32",
            Ty::F40 => "f40",
            Ty::Ptr => "ptr",
        }
    }

    pub fn from_name(s: &str) -> Option<Ty> {
        Some(match s {
            "i1" => Ty::I1,
            "i8" => Ty::I8,
            "i16" => Ty::I16,
            "i32" => Ty::I32,
            "f40" => Ty::F40,
            "ptr" => Ty::Ptr,
            _ => return None,
        })
    }

    /// `v` truncated to this type, as an unsigned bit pattern.
    pub fn wrap(self, v: u64) -> u64 {
        v & self.mask()
    }

    /// `v` (a bit pattern of this type) sign-extended.
    pub fn signed(self, v: u64) -> i64 {
        let b = self.bits();
        if b >= 64 {
            return v as i64;
        }
        let s = 64 - b;
        ((v << s) as i64) >> s
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// An SSA value of one function (`%n`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Value(pub u32);

/// A basic block of one function (`bN`). Block 0 is the entry; its
/// parameters are the function's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u32);

/// A frame slot of one function (`$n`): memory for a local whose address
/// is taken or that is not promoted to SSA.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SlotId(pub u32);

/// A source variable of one function (`!n`) for debug info.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VarId(pub u32);

/// A source position. `line == 0` means compiler-generated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Loc {
    pub file: u32,
    pub line: u32,
    pub col: u32,
}

impl Loc {
    pub const NONE: Loc = Loc { file: 0, line: 0, col: 0 };
    pub fn new(file: u32, line: u32, col: u32) -> Loc {
        Loc { file, line, col }
    }
    pub fn is_none(&self) -> bool {
        self.line == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    UDiv,
    SDiv,
    URem,
    SRem,
    And,
    Or,
    Xor,
    Shl,
    LShr,
    AShr,
}

impl BinOp {
    pub const ALL: [BinOp; 13] = [
        BinOp::Add,
        BinOp::Sub,
        BinOp::Mul,
        BinOp::UDiv,
        BinOp::SDiv,
        BinOp::URem,
        BinOp::SRem,
        BinOp::And,
        BinOp::Or,
        BinOp::Xor,
        BinOp::Shl,
        BinOp::LShr,
        BinOp::AShr,
    ];
    pub fn name(self) -> &'static str {
        match self {
            BinOp::Add => "add",
            BinOp::Sub => "sub",
            BinOp::Mul => "mul",
            BinOp::UDiv => "udiv",
            BinOp::SDiv => "sdiv",
            BinOp::URem => "urem",
            BinOp::SRem => "srem",
            BinOp::And => "and",
            BinOp::Or => "or",
            BinOp::Xor => "xor",
            BinOp::Shl => "shl",
            BinOp::LShr => "lshr",
            BinOp::AShr => "ashr",
        }
    }
    pub fn from_name(s: &str) -> Option<BinOp> {
        BinOp::ALL.iter().copied().find(|o| o.name() == s)
    }
    pub fn commutative(self) -> bool {
        matches!(self, BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or | BinOp::Xor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CmpOp {
    Eq,
    Ne,
    Ult,
    Ule,
    Ugt,
    Uge,
    Slt,
    Sle,
    Sgt,
    Sge,
}

impl CmpOp {
    pub const ALL: [CmpOp; 10] =
        [CmpOp::Eq, CmpOp::Ne, CmpOp::Ult, CmpOp::Ule, CmpOp::Ugt, CmpOp::Uge, CmpOp::Slt, CmpOp::Sle, CmpOp::Sgt, CmpOp::Sge];
    pub fn name(self) -> &'static str {
        match self {
            CmpOp::Eq => "eq",
            CmpOp::Ne => "ne",
            CmpOp::Ult => "ult",
            CmpOp::Ule => "ule",
            CmpOp::Ugt => "ugt",
            CmpOp::Uge => "uge",
            CmpOp::Slt => "slt",
            CmpOp::Sle => "sle",
            CmpOp::Sgt => "sgt",
            CmpOp::Sge => "sge",
        }
    }
    pub fn from_name(s: &str) -> Option<CmpOp> {
        CmpOp::ALL.iter().copied().find(|o| o.name() == s)
    }
    /// The comparison with its operands swapped (`a < b` == `b > a`).
    pub fn swapped(self) -> CmpOp {
        match self {
            CmpOp::Eq => CmpOp::Eq,
            CmpOp::Ne => CmpOp::Ne,
            CmpOp::Ult => CmpOp::Ugt,
            CmpOp::Ule => CmpOp::Uge,
            CmpOp::Ugt => CmpOp::Ult,
            CmpOp::Uge => CmpOp::Ule,
            CmpOp::Slt => CmpOp::Sgt,
            CmpOp::Sle => CmpOp::Sge,
            CmpOp::Sgt => CmpOp::Slt,
            CmpOp::Sge => CmpOp::Sle,
        }
    }
    /// The negated comparison (`!(a < b)` == `a >= b`).
    pub fn inverse(self) -> CmpOp {
        match self {
            CmpOp::Eq => CmpOp::Ne,
            CmpOp::Ne => CmpOp::Eq,
            CmpOp::Ult => CmpOp::Uge,
            CmpOp::Ule => CmpOp::Ugt,
            CmpOp::Ugt => CmpOp::Ule,
            CmpOp::Uge => CmpOp::Ult,
            CmpOp::Slt => CmpOp::Sge,
            CmpOp::Sle => CmpOp::Sgt,
            CmpOp::Sgt => CmpOp::Sle,
            CmpOp::Sge => CmpOp::Slt,
        }
    }
    pub fn is_signed(self) -> bool {
        matches!(self, CmpOp::Slt | CmpOp::Sle | CmpOp::Sgt | CmpOp::Sge)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CastOp {
    Zext,
    Sext,
    Trunc,
    /// `ptr` -> `i16`.
    PtrToInt,
    /// `i16` -> `ptr`.
    IntToPtr,
}

impl CastOp {
    pub fn name(self) -> &'static str {
        match self {
            CastOp::Zext => "zext",
            CastOp::Sext => "sext",
            CastOp::Trunc => "trunc",
            CastOp::PtrToInt => "ptrtoint",
            CastOp::IntToPtr => "inttoptr",
        }
    }
    pub fn from_name(s: &str) -> Option<CastOp> {
        Some(match s {
            "zext" => CastOp::Zext,
            "sext" => CastOp::Sext,
            "trunc" => CastOp::Trunc,
            "ptrtoint" => CastOp::PtrToInt,
            "inttoptr" => CastOp::IntToPtr,
            _ => return None,
        })
    }
}

/// Built-in operations with memory or machine effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intr {
    /// `memcpy dst:ptr, src:ptr, len:i16` (regions may not overlap).
    MemCpy,
    /// `memset dst:ptr, byte:i8, len:i16`.
    MemSet,
    /// `in port:i16 -> i8`.
    In,
    /// `out port:i16, byte:i8`.
    Out,
    Halt,
    Di,
    Ei,
}

impl Intr {
    pub fn name(self) -> &'static str {
        match self {
            Intr::MemCpy => "memcpy",
            Intr::MemSet => "memset",
            Intr::In => "in",
            Intr::Out => "out",
            Intr::Halt => "halt",
            Intr::Di => "di",
            Intr::Ei => "ei",
        }
    }
    pub fn from_name(s: &str) -> Option<Intr> {
        Some(match s {
            "memcpy" => Intr::MemCpy,
            "memset" => Intr::MemSet,
            "in" => Intr::In,
            "out" => Intr::Out,
            "halt" => Intr::Halt,
            "di" => Intr::Di,
            "ei" => Intr::Ei,
            _ => return None,
        })
    }
    /// Operand types and result type.
    pub fn signature(self) -> (&'static [Ty], Option<Ty>) {
        match self {
            Intr::MemCpy => (&[Ty::Ptr, Ty::Ptr, Ty::I16], None),
            Intr::MemSet => (&[Ty::Ptr, Ty::I8, Ty::I16], None),
            Intr::In => (&[Ty::I16], Some(Ty::I8)),
            Intr::Out => (&[Ty::I16, Ty::I8], None),
            Intr::Halt | Intr::Di | Intr::Ei => (&[], None),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Callee {
    /// A function or extern by its IR name.
    Direct(String),
    /// Through a `ptr` value (default ABI).
    Indirect(Value),
}

/// What a `dbg.value` says a variable holds from here on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DbgVal {
    Value(Value),
    Const(i64),
    /// Unknown here (optimised away).
    Undef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// An integer constant of the result type (bit pattern).
    Const(i64),
    /// Address of a global or function (by IR name) plus a byte offset.
    Addr(String, i32),
    /// Address of a frame slot.
    SlotAddr(SlotId),
    Bin(BinOp, Value, Value),
    Un(UnOp, Value),
    /// Gives `i1`.
    Cmp(CmpOp, Value, Value),
    Cast(CastOp, Value),
    /// `ptr + i16` (keeps the base visible for address folding).
    PtrAdd(Value, Value),
    /// `cond ? a : b` (`cond` is `i1`).
    Select(Value, Value, Value),
    /// Load of the result type; `true` = volatile.
    Load(Value, bool),
    /// `store ptr, value`; `true` = volatile.
    Store(Value, Value, bool),
    Call(Callee, Vec<Value>),
    Intrinsic(Intr, Vec<Value>),
    DbgValue(VarId, DbgVal),
    /// The variable lives in this slot (debug builds; until mem2reg).
    DbgDeclare(VarId, SlotId),
    /// Start of a source statement (the instruction's location).
    Stmt,
    /// Inline assembler (BASIC `ASM ... END ASM`): emitted as written,
    /// with every register and the flags clobbered and any memory read or
    /// written. A result value is what the default ABI's result location
    /// (A, HL, DEHL) holds after it.
    Asm(String),
}

impl Op {
    /// Values this operation reads (debug uses included).
    pub fn uses(&self) -> Vec<Value> {
        match self {
            Op::Const(_) | Op::Addr(..) | Op::SlotAddr(_) | Op::DbgDeclare(..) | Op::Stmt | Op::Asm(_) => vec![],
            Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::PtrAdd(a, b) | Op::Store(a, b, _) => vec![*a, *b],
            Op::Un(_, a) | Op::Cast(_, a) | Op::Load(a, _) => vec![*a],
            Op::Select(c, a, b) => vec![*c, *a, *b],
            Op::Call(c, args) => {
                let mut v = args.clone();
                if let Callee::Indirect(p) = c {
                    v.insert(0, *p);
                }
                v
            }
            Op::Intrinsic(_, args) => args.clone(),
            Op::DbgValue(_, DbgVal::Value(v)) => vec![*v],
            Op::DbgValue(..) => vec![],
        }
    }

    /// Rewrite every used value through `f`.
    pub fn map_uses(&mut self, f: &mut dyn FnMut(Value) -> Value) {
        match self {
            Op::Const(_) | Op::Addr(..) | Op::SlotAddr(_) | Op::DbgDeclare(..) | Op::Stmt | Op::Asm(_) => {}
            Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::PtrAdd(a, b) | Op::Store(a, b, _) => {
                *a = f(*a);
                *b = f(*b);
            }
            Op::Un(_, a) | Op::Cast(_, a) | Op::Load(a, _) => *a = f(*a),
            Op::Select(c, a, b) => {
                *c = f(*c);
                *a = f(*a);
                *b = f(*b);
            }
            Op::Call(c, args) => {
                if let Callee::Indirect(p) = c {
                    *p = f(*p);
                }
                for a in args {
                    *a = f(*a);
                }
            }
            Op::Intrinsic(_, args) => {
                for a in args {
                    *a = f(*a);
                }
            }
            Op::DbgValue(_, DbgVal::Value(v)) => *v = f(*v),
            Op::DbgValue(..) => {}
        }
    }

    /// May it be removed when its result is unused?
    pub fn is_pure(&self) -> bool {
        match self {
            Op::Const(_)
            | Op::Addr(..)
            | Op::SlotAddr(_)
            | Op::Bin(..)
            | Op::Un(..)
            | Op::Cmp(..)
            | Op::Cast(..)
            | Op::PtrAdd(..)
            | Op::Select(..) => true,
            Op::Load(_, volatile) => !volatile,
            _ => false,
        }
    }

    pub fn is_debug(&self) -> bool {
        matches!(self, Op::DbgValue(..) | Op::DbgDeclare(..) | Op::Stmt)
    }
}

/// One instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inst {
    pub res: Option<Value>,
    pub op: Op,
    pub loc: Loc,
    /// Lexical scope (index into [`Function::scopes`]).
    pub scope: u32,
}

/// A branch target with the arguments for the block's parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub block: BlockId,
    pub args: Vec<Value>,
}

impl Target {
    pub fn new(block: BlockId, args: Vec<Value>) -> Target {
        Target { block, args }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Term {
    Br(Target),
    /// `i1` condition: true -> first target.
    CondBr(Value, Target, Target),
    /// Integer value; first matching case, else the default.
    Switch(Value, Vec<(i64, Target)>, Target),
    Ret(Option<Value>),
    Unreachable,
}

impl Term {
    pub fn targets(&self) -> Vec<&Target> {
        match self {
            Term::Br(t) => vec![t],
            Term::CondBr(_, a, b) => vec![a, b],
            Term::Switch(_, cases, d) => {
                let mut v: Vec<&Target> = cases.iter().map(|(_, t)| t).collect();
                v.push(d);
                v
            }
            Term::Ret(_) | Term::Unreachable => vec![],
        }
    }

    pub fn targets_mut(&mut self) -> Vec<&mut Target> {
        match self {
            Term::Br(t) => vec![t],
            Term::CondBr(_, a, b) => vec![a, b],
            Term::Switch(_, cases, d) => {
                let mut v: Vec<&mut Target> = cases.iter_mut().map(|(_, t)| t).collect();
                v.push(d);
                v
            }
            Term::Ret(_) | Term::Unreachable => vec![],
        }
    }

    pub fn successors(&self) -> Vec<BlockId> {
        self.targets().iter().map(|t| t.block).collect()
    }

    pub fn uses(&self) -> Vec<Value> {
        let mut v = match self {
            Term::CondBr(c, ..) | Term::Switch(c, ..) => vec![*c],
            Term::Ret(Some(r)) => vec![*r],
            _ => vec![],
        };
        for t in self.targets() {
            v.extend(t.args.iter().copied());
        }
        v
    }

    pub fn map_uses(&mut self, f: &mut dyn FnMut(Value) -> Value) {
        match self {
            Term::CondBr(c, ..) | Term::Switch(c, ..) => *c = f(*c),
            Term::Ret(Some(r)) => *r = f(*r),
            _ => {}
        }
        for t in self.targets_mut() {
            for a in &mut t.args {
                *a = f(*a);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub params: Vec<Value>,
    pub insts: Vec<Inst>,
    pub term: Term,
    pub term_loc: Loc,
    pub term_scope: u32,
}

/// Memory for a local.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub size: u16,
    pub align: u16,
    /// Source name (for listings and debug info), may be empty.
    pub name: String,
    /// The caller's stack word(s) of parameter `k` (`stdcall` and
    /// `fastcall` functions: the parameter lives where the caller pushed
    /// it, as Boriel's inline asm expects); `None`: frame memory.
    pub param: Option<u32>,
}

/// A source variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbgVar {
    pub name: String,
    /// Index into [`Module::types`].
    pub ty: TypeId,
    pub scope: u32,
    pub line: u32,
    /// Parameter index, if it is one.
    pub param: Option<u32>,
}

/// A lexical scope of a function; scope 0 is the function body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrScope {
    pub parent: Option<u32>,
    /// The body of a function inlined here (`passes::inline`): the
    /// callee's name and the call's location. Its code is an inline site
    /// in the debug info (a frame of its own in the call stack).
    pub inlined: Option<(String, Loc)>,
}

/// A function's calling convention.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CallConv {
    /// The default ABI (DESIGN.md section 4): A/HL, E/DE, C/BC, then the
    /// stack (caller pops).
    #[default]
    Default,
    /// Boriel's STDCALL: every argument pushed right to left as words
    /// (8-bit values in the high byte, 32-bit high word first), an IX
    /// frame (`push ix / ld ix,0 / add ix,sp`: arguments from `ix+4`), the
    /// callee pops them.
    Stdcall,
    /// Boriel's FASTCALL: the first argument in A / HL / DEHL, the others
    /// pushed as for `Stdcall` and popped by the callee.
    Fastcall,
}

impl CallConv {
    pub fn name(self) -> &'static str {
        match self {
            CallConv::Default => "default",
            CallConv::Stdcall => "stdcall",
            CallConv::Fastcall => "fastcall",
        }
    }
}

/// Function attributes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FnAttrs {
    /// File-local (C `static`).
    pub internal: bool,
    /// Returns a C `_Bool` (A = 0/1 and Z set iff false).
    pub ret_bool: bool,
    /// An interrupt handler root (`__interrupt`).
    pub interrupt: bool,
    /// Placement section (`fast`, `cold`, ...), empty = default.
    pub section: String,
    /// Calling convention.
    pub conv: CallConv,
    /// A `fastcall` function whose body is inline assembler only: the
    /// assembler removes the stack arguments itself (Boriel's rule).
    pub asm_pops: bool,
    /// Never inlined (C `__attribute__((noinline))` or `__noinline`,
    /// BASIC `#pragma zxc_noinline`; M7.1).
    pub noinline: bool,
    /// Rarely run (C `__attribute__((cold))` or `__cold`, BASIC `#pragma
    /// zxc_cold`; M11): `[compact] = "cold"` makes its code compact.
    pub cold: bool,
    /// Kept in a release build even when nothing references it (C
    /// `__attribute__((used))` or `__used`, BASIC `#pragma zxc_used`;
    /// M12a's `dead-fns`).
    pub used: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// IR name (the source name; unique in the module).
    pub name: String,
    /// Assembler symbol (`_name` for C).
    pub symbol: String,
    pub params: Vec<Ty>,
    pub ret: Option<Ty>,
    pub blocks: Vec<Block>,
    /// Type of every value.
    pub vtypes: Vec<Ty>,
    pub slots: Vec<Slot>,
    pub vars: Vec<DbgVar>,
    pub scopes: Vec<IrScope>,
    pub attrs: FnAttrs,
    /// Where it is defined.
    pub loc: Loc,
    /// Debug type of the function (`Type::Function`), if known.
    pub dbg_ty: Option<TypeId>,
}

impl Function {
    /// A function with an entry block whose parameters are `params`.
    pub fn new(name: &str, params: &[Ty], ret: Option<Ty>) -> Function {
        let mut f = Function {
            name: name.into(),
            symbol: format!("_{name}"),
            params: params.to_vec(),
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
        let entry = f.add_block();
        for &t in params {
            let v = f.new_value(t);
            f.blocks[entry.0 as usize].params.push(v);
        }
        f
    }

    pub fn new_value(&mut self, t: Ty) -> Value {
        self.vtypes.push(t);
        Value(self.vtypes.len() as u32 - 1)
    }

    pub fn ty(&self, v: Value) -> Ty {
        self.vtypes[v.0 as usize]
    }

    pub fn add_block(&mut self) -> BlockId {
        self.blocks.push(Block { params: Vec::new(), insts: Vec::new(), term: Term::Unreachable, term_loc: Loc::NONE, term_scope: 0 });
        BlockId(self.blocks.len() as u32 - 1)
    }

    pub fn block(&self, b: BlockId) -> &Block {
        &self.blocks[b.0 as usize]
    }

    pub fn block_mut(&mut self, b: BlockId) -> &mut Block {
        &mut self.blocks[b.0 as usize]
    }

    pub fn add_slot(&mut self, size: u16, align: u16, name: &str) -> SlotId {
        self.slots.push(Slot { size, align, name: name.into(), param: None });
        SlotId(self.slots.len() as u32 - 1)
    }

    /// A slot that is parameter `k`'s stack location (`stdcall`,
    /// `fastcall`).
    pub fn add_param_slot(&mut self, size: u16, name: &str, k: u32) -> SlotId {
        self.slots.push(Slot { size, align: 1, name: name.into(), param: Some(k) });
        SlotId(self.slots.len() as u32 - 1)
    }

    /// Does the function contain inline assembler?
    pub fn has_asm(&self) -> bool {
        self.blocks.iter().any(|b| b.insts.iter().any(|i| matches!(i.op, Op::Asm(_))))
    }

    pub fn add_var(&mut self, v: DbgVar) -> VarId {
        self.vars.push(v);
        VarId(self.vars.len() as u32 - 1)
    }

    pub fn add_scope(&mut self, parent: u32) -> u32 {
        self.scopes.push(IrScope { parent: Some(parent), inlined: None });
        self.scopes.len() as u32 - 1
    }

    pub fn entry_params(&self) -> &[Value] {
        &self.blocks[0].params
    }

    /// Predecessors of every block (a block appears once per edge).
    pub fn predecessors(&self) -> Vec<Vec<BlockId>> {
        let mut p = vec![Vec::new(); self.blocks.len()];
        for (i, b) in self.blocks.iter().enumerate() {
            for s in b.term.successors() {
                p[s.0 as usize].push(BlockId(i as u32));
            }
        }
        p
    }

    /// Blocks reachable from the entry in reverse post-order.
    pub fn rpo(&self) -> Vec<BlockId> {
        let n = self.blocks.len();
        let mut seen = vec![false; n];
        let mut post = Vec::with_capacity(n);
        let mut stack: Vec<(BlockId, usize)> = vec![(BlockId(0), 0)];
        if n == 0 {
            return post;
        }
        seen[0] = true;
        while let Some((b, i)) = stack.pop() {
            let succ = self.blocks[b.0 as usize].term.successors();
            if i < succ.len() {
                stack.push((b, i + 1));
                let s = succ[i];
                if !seen[s.0 as usize] {
                    seen[s.0 as usize] = true;
                    stack.push((s, 0));
                }
            } else {
                post.push(b);
            }
        }
        post.reverse();
        post
    }

    /// The instruction defining each value: (block, index), or for block
    /// parameters (block, usize::MAX).
    pub fn def_sites(&self) -> Vec<Option<(BlockId, usize)>> {
        let mut d = vec![None; self.vtypes.len()];
        for (bi, b) in self.blocks.iter().enumerate() {
            for p in &b.params {
                d[p.0 as usize] = Some((BlockId(bi as u32), usize::MAX));
            }
            for (ii, inst) in b.insts.iter().enumerate() {
                if let Some(r) = inst.res {
                    d[r.0 as usize] = Some((BlockId(bi as u32), ii));
                }
            }
        }
        d
    }

    /// Number of (non-debug) uses of every value.
    pub fn use_counts(&self, include_debug: bool) -> Vec<u32> {
        let mut c = vec![0u32; self.vtypes.len()];
        for b in &self.blocks {
            for i in &b.insts {
                if !include_debug && i.op.is_debug() {
                    continue;
                }
                for u in i.op.uses() {
                    c[u.0 as usize] += 1;
                }
            }
            for u in b.term.uses() {
                c[u.0 as usize] += 1;
            }
        }
        c
    }

    /// Replace every use of a value through `map` (`map[v]` = replacement).
    pub fn replace_uses(&mut self, map: &dyn Fn(Value) -> Value) {
        for b in &mut self.blocks {
            for i in &mut b.insts {
                i.op.map_uses(&mut |v| map(v));
            }
            b.term.map_uses(&mut |v| map(v));
        }
    }

    /// The constant a value is defined as, if any.
    pub fn const_of(&self, v: Value) -> Option<i64> {
        for b in &self.blocks {
            for i in &b.insts {
                if i.res == Some(v) {
                    return match i.op {
                        Op::Const(c) => Some(c),
                        _ => None,
                    };
                }
            }
        }
        None
    }

    /// Result type of an instruction (`None` for those without a result).
    pub fn result_type(&self, inst: &Inst) -> Option<Ty> {
        inst.res.map(|r| self.ty(r))
    }
}

/// Initial bytes of a global.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Init {
    Bytes(Vec<u8>),
    /// The 2-byte address of a global or function plus an offset.
    Addr(String, i32),
    Zero(u16),
}

impl Init {
    pub fn size(&self) -> u16 {
        match self {
            Init::Bytes(b) => b.len() as u16,
            Init::Addr(..) => 2,
            Init::Zero(n) => *n,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Global {
    pub name: String,
    pub symbol: String,
    pub size: u16,
    pub align: u16,
    /// `None`: zero-initialised (BSS).
    pub init: Option<Vec<Init>>,
    pub konst: bool,
    pub volatile: bool,
    pub internal: bool,
    /// Debug type and declaring line.
    pub dbg: Option<(TypeId, Loc)>,
    /// Defined elsewhere (asm `;@ var`, or another language): no storage.
    pub external: bool,
}

/// A function declared but not defined in IR: an asm routine, a runtime
/// entry, a C function in another file of the same program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extern {
    pub name: String,
    pub symbol: String,
    pub params: Vec<Ty>,
    pub ret: Option<Ty>,
    /// `;@` contract text; `None` = default ABI.
    pub contract: Option<String>,
    pub ret_bool: bool,
}

/// A source file of the module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SrcFile {
    pub path: String,
    pub lang: Lang,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Module {
    pub files: Vec<SrcFile>,
    /// Debug types (shared model with the `.fdbg`).
    pub types: Vec<DbgType>,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
    pub externs: Vec<Extern>,
    /// 128K banking (M8): globals placed in a RAM bank (global name, bank
    /// 0-7), from C's `__bank(n)`. Functions carry theirs in
    /// `attrs.section` (`"bank3"`).
    pub data_banks: Vec<(String, u8)>,
}

/// A callee's signature, from a function or an extern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sig {
    pub params: Vec<Ty>,
    pub ret: Option<Ty>,
}

impl Module {
    pub fn function(&self, name: &str) -> Option<&Function> {
        self.functions.iter().find(|f| f.name == name)
    }

    pub fn function_mut(&mut self, name: &str) -> Option<&mut Function> {
        self.functions.iter_mut().find(|f| f.name == name)
    }

    pub fn global(&self, name: &str) -> Option<&Global> {
        self.globals.iter().find(|g| g.name == name)
    }

    pub fn extern_(&self, name: &str) -> Option<&Extern> {
        self.externs.iter().find(|e| e.name == name)
    }

    /// Signature of a function or extern.
    pub fn sig(&self, name: &str) -> Option<Sig> {
        if let Some(f) = self.function(name) {
            return Some(Sig { params: f.params.clone(), ret: f.ret });
        }
        self.extern_(name).map(|e| Sig { params: e.params.clone(), ret: e.ret })
    }

    /// Is `name` a global, function or extern?
    pub fn has_symbol(&self, name: &str) -> bool {
        self.global(name).is_some() || self.function(name).is_some() || self.extern_(name).is_some()
    }

    /// Add a debug type (deduplicated).
    pub fn add_type(&mut self, t: DbgType) -> TypeId {
        if let Some(i) = self.types.iter().position(|x| *x == t) {
            return i as TypeId;
        }
        self.types.push(t);
        (self.types.len() - 1) as TypeId
    }

    pub fn add_file(&mut self, path: &str, lang: Lang) -> u32 {
        if let Some(i) = self.files.iter().position(|f| f.path == path) {
            return i as u32;
        }
        self.files.push(SrcFile { path: path.into(), lang });
        self.files.len() as u32 - 1
    }
}

// ------------------------------------------------------------ semantics

/// `a op b` on bit patterns of type `t` (the reference semantics, used by
/// the interpreter and constant folding).
pub fn eval_bin(op: BinOp, t: Ty, a: u64, b: u64) -> u64 {
    let (a, b) = (t.wrap(a), t.wrap(b));
    let bits = t.bits() as u64;
    let r = match op {
        BinOp::Add => a.wrapping_add(b),
        BinOp::Sub => a.wrapping_sub(b),
        BinOp::Mul => a.wrapping_mul(b),
        BinOp::UDiv => a.checked_div(b).unwrap_or(t.mask()),
        BinOp::URem => {
            if b == 0 {
                a
            } else {
                a % b
            }
        }
        BinOp::SDiv => {
            let (x, y) = (t.signed(a), t.signed(b));
            if y == 0 {
                if x < 0 { 1 } else { u64::MAX }
            } else {
                x.wrapping_div(y) as u64
            }
        }
        BinOp::SRem => {
            let (x, y) = (t.signed(a), t.signed(b));
            if y == 0 { a } else { x.wrapping_rem(y) as u64 }
        }
        BinOp::And => a & b,
        BinOp::Or => a | b,
        BinOp::Xor => a ^ b,
        BinOp::Shl => {
            if b >= bits {
                0
            } else {
                a << b
            }
        }
        BinOp::LShr => {
            if b >= bits {
                0
            } else {
                a >> b
            }
        }
        BinOp::AShr => {
            let x = t.signed(a);
            (if b >= bits { x >> 63 } else { x >> b }) as u64
        }
    };
    t.wrap(r)
}

pub fn eval_un(op: UnOp, t: Ty, a: u64) -> u64 {
    t.wrap(match op {
        UnOp::Neg => a.wrapping_neg(),
        UnOp::Not => !a,
    })
}

pub fn eval_cmp(op: CmpOp, t: Ty, a: u64, b: u64) -> bool {
    let (a, b) = (t.wrap(a), t.wrap(b));
    let (x, y) = (t.signed(a), t.signed(b));
    match op {
        CmpOp::Eq => a == b,
        CmpOp::Ne => a != b,
        CmpOp::Ult => a < b,
        CmpOp::Ule => a <= b,
        CmpOp::Ugt => a > b,
        CmpOp::Uge => a >= b,
        CmpOp::Slt => x < y,
        CmpOp::Sle => x <= y,
        CmpOp::Sgt => x > y,
        CmpOp::Sge => x >= y,
    }
}

pub fn eval_cast(op: CastOp, from: Ty, to: Ty, a: u64) -> u64 {
    let a = from.wrap(a);
    to.wrap(match op {
        CastOp::Sext => from.signed(a) as u64,
        _ => a,
    })
}

// ------------------------------------------------------------ builder

/// Appends instructions to a function, tracking the current block, source
/// location and scope.
pub struct Builder<'f> {
    pub f: &'f mut Function,
    pub cur: BlockId,
    pub loc: Loc,
    pub scope: u32,
    /// Blocks that already have their terminator.
    terminated: Vec<bool>,
}

impl<'f> Builder<'f> {
    pub fn new(f: &'f mut Function) -> Builder<'f> {
        let n = f.blocks.len();
        Builder { f, cur: BlockId(0), loc: Loc::NONE, scope: 0, terminated: vec![false; n] }
    }

    pub fn new_block(&mut self, params: &[Ty]) -> BlockId {
        let b = self.f.add_block();
        for &t in params {
            let v = self.f.new_value(t);
            self.f.blocks[b.0 as usize].params.push(v);
        }
        self.terminated.push(false);
        b
    }

    pub fn params(&self, b: BlockId) -> Vec<Value> {
        self.f.blocks[b.0 as usize].params.clone()
    }

    pub fn switch_to(&mut self, b: BlockId) {
        self.cur = b;
    }

    /// Has the current block got its terminator?
    pub fn is_terminated(&self) -> bool {
        self.terminated[self.cur.0 as usize]
    }

    pub fn set_loc(&mut self, loc: Loc) {
        self.loc = loc;
    }

    fn push(&mut self, res: Option<Ty>, op: Op) -> Option<Value> {
        let res = res.map(|t| self.f.new_value(t));
        let inst = Inst { res, op, loc: self.loc, scope: self.scope };
        self.f.blocks[self.cur.0 as usize].insts.push(inst);
        res
    }

    fn val(&mut self, t: Ty, op: Op) -> Value {
        self.push(Some(t), op).expect("result")
    }

    pub fn ty(&self, v: Value) -> Ty {
        self.f.ty(v)
    }

    pub fn iconst(&mut self, t: Ty, v: i64) -> Value {
        self.val(t, Op::Const(t.wrap(v as u64) as i64))
    }

    pub fn addr(&mut self, name: &str, off: i32) -> Value {
        self.val(Ty::Ptr, Op::Addr(name.into(), off))
    }

    pub fn slot_addr(&mut self, s: SlotId) -> Value {
        self.val(Ty::Ptr, Op::SlotAddr(s))
    }

    pub fn bin(&mut self, op: BinOp, a: Value, b: Value) -> Value {
        let t = self.ty(a);
        self.val(t, Op::Bin(op, a, b))
    }

    pub fn un(&mut self, op: UnOp, a: Value) -> Value {
        let t = self.ty(a);
        self.val(t, Op::Un(op, a))
    }

    pub fn cmp(&mut self, op: CmpOp, a: Value, b: Value) -> Value {
        self.val(Ty::I1, Op::Cmp(op, a, b))
    }

    /// A conversion to `to`; no instruction when the type already matches.
    pub fn cast(&mut self, op: CastOp, v: Value, to: Ty) -> Value {
        if self.ty(v) == to {
            return v;
        }
        self.val(to, Op::Cast(op, v))
    }

    /// Integer resize: zext/sext/trunc as needed; ptr <-> i16 conversions.
    pub fn resize(&mut self, v: Value, to: Ty, signed: bool) -> Value {
        let from = self.ty(v);
        if from == to {
            return v;
        }
        match (from, to) {
            (Ty::Ptr, Ty::I16) => self.cast(CastOp::PtrToInt, v, to),
            (Ty::I16, Ty::Ptr) => self.cast(CastOp::IntToPtr, v, to),
            (Ty::Ptr, _) => {
                let i = self.cast(CastOp::PtrToInt, v, Ty::I16);
                self.resize(i, to, signed)
            }
            (_, Ty::Ptr) => {
                let i = self.resize(v, Ty::I16, signed);
                self.cast(CastOp::IntToPtr, i, Ty::Ptr)
            }
            _ if from.bits() > to.bits() => self.cast(CastOp::Trunc, v, to),
            _ if signed && from != Ty::I1 => self.cast(CastOp::Sext, v, to),
            _ => self.cast(CastOp::Zext, v, to),
        }
    }

    pub fn ptradd(&mut self, p: Value, n: Value) -> Value {
        self.val(Ty::Ptr, Op::PtrAdd(p, n))
    }

    pub fn select(&mut self, c: Value, a: Value, b: Value) -> Value {
        let t = self.ty(a);
        self.val(t, Op::Select(c, a, b))
    }

    pub fn load(&mut self, t: Ty, p: Value, volatile: bool) -> Value {
        self.val(t, Op::Load(p, volatile))
    }

    pub fn store(&mut self, p: Value, v: Value, volatile: bool) {
        self.push(None, Op::Store(p, v, volatile));
    }

    pub fn call(&mut self, callee: Callee, args: Vec<Value>, ret: Option<Ty>) -> Option<Value> {
        self.push(ret, Op::Call(callee, args))
    }

    pub fn intrinsic(&mut self, i: Intr, args: Vec<Value>) -> Option<Value> {
        let ret = i.signature().1;
        self.push(ret, Op::Intrinsic(i, args))
    }

    pub fn stmt(&mut self) {
        self.push(None, Op::Stmt);
    }

    /// Inline assembler; with `ret`, a value of that type read from the
    /// default result location afterwards.
    pub fn asm(&mut self, text: &str, ret: Option<Ty>) -> Option<Value> {
        self.push(ret, Op::Asm(text.to_string()))
    }

    pub fn dbg_declare(&mut self, var: VarId, slot: SlotId) {
        self.push(None, Op::DbgDeclare(var, slot));
    }

    pub fn dbg_value(&mut self, var: VarId, v: DbgVal) {
        self.push(None, Op::DbgValue(var, v));
    }

    fn terminate(&mut self, t: Term) {
        if self.is_terminated() {
            return;
        }
        let b = &mut self.f.blocks[self.cur.0 as usize];
        b.term = t;
        b.term_loc = self.loc;
        b.term_scope = self.scope;
        self.terminated[self.cur.0 as usize] = true;
    }

    pub fn br(&mut self, b: BlockId, args: Vec<Value>) {
        self.terminate(Term::Br(Target::new(b, args)));
    }

    pub fn cond_br(&mut self, c: Value, t: BlockId, targs: Vec<Value>, e: BlockId, eargs: Vec<Value>) {
        self.terminate(Term::CondBr(c, Target::new(t, targs), Target::new(e, eargs)));
    }

    pub fn switch(&mut self, v: Value, cases: Vec<(i64, BlockId)>, default: BlockId) {
        let cases = cases.into_iter().map(|(c, b)| (c, Target::new(b, vec![]))).collect();
        self.terminate(Term::Switch(v, cases, Target::new(default, vec![])));
    }

    pub fn ret(&mut self, v: Option<Value>) {
        self.terminate(Term::Ret(v));
    }

    pub fn unreachable(&mut self) {
        self.terminate(Term::Unreachable);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantics() {
        assert_eq!(eval_bin(BinOp::Add, Ty::I8, 200, 100), 44);
        assert_eq!(eval_bin(BinOp::SDiv, Ty::I16, (-7i64) as u64, 2), Ty::I16.wrap((-3i64) as u64));
        assert_eq!(eval_bin(BinOp::SRem, Ty::I16, (-7i64) as u64, 2), Ty::I16.wrap((-1i64) as u64));
        assert_eq!(eval_bin(BinOp::UDiv, Ty::I16, 5, 0), 0xFFFF);
        assert_eq!(eval_bin(BinOp::URem, Ty::I16, 5, 0), 5);
        assert_eq!(eval_bin(BinOp::SDiv, Ty::I16, 5, 0), 0xFFFF);
        assert_eq!(eval_bin(BinOp::SDiv, Ty::I16, 0xFFFB, 0), 1);
        assert_eq!(eval_bin(BinOp::SDiv, Ty::I16, 0x8000, 0xFFFF), 0x8000);
        assert_eq!(eval_bin(BinOp::SRem, Ty::I16, 0x8000, 0xFFFF), 0);
        assert_eq!(eval_bin(BinOp::Shl, Ty::I16, 1, 16), 0);
        assert_eq!(eval_bin(BinOp::AShr, Ty::I8, 0x80, 9), 0xFF);
        assert_eq!(eval_bin(BinOp::LShr, Ty::I32, 0x8000_0000, 31), 1);
        assert!(eval_cmp(CmpOp::Slt, Ty::I8, 0xFF, 0));
        assert!(!eval_cmp(CmpOp::Ult, Ty::I8, 0xFF, 0));
        assert_eq!(eval_cast(CastOp::Sext, Ty::I8, Ty::I16, 0x80), 0xFF80);
        assert_eq!(eval_cast(CastOp::Zext, Ty::I1, Ty::I16, 1), 1);
        assert_eq!(eval_cast(CastOp::Trunc, Ty::I32, Ty::I8, 0x1234_5678), 0x78);
    }
}
