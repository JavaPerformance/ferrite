//! The typed AST the parser builds and `lower` turns into IR. Every
//! expression carries its C type (implicit conversions are explicit
//! `Cast`/`Decay` nodes), so lowering needs no type rules of its own.

use std::rc::Rc;

use crate::pp::Pos;
use crate::types::{BitField, CType, EnumDef, FnType, StructDef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    And,
    Or,
    Xor,
    Shl,
    Shr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum COp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    MemCpy,
    MemSet,
    In,
    Out,
    Halt,
    Di,
    Ei,
}

/// What a compound assignment does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpA {
    Bin(BOp),
    /// Pointer += / -= integer, element size, subtract?
    Ptr(u32, bool),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub k: EK,
    pub ty: CType,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub enum EK {
    /// An integer constant (value already wrapped to `ty`).
    Num(i64),
    /// A string literal (index into `Tu::strings`); type `char[n]`.
    Str(u32),
    Local(u32),
    /// A file-scope object by its TU-level name.
    Global(Rc<str>),
    Func(Rc<str>),
    Neg(Box<Expr>),
    BitNot(Box<Expr>),
    /// `!x`: int 0/1.
    Not(Box<Expr>),
    Deref(Box<Expr>),
    Addr(Box<Expr>),
    /// Operands already converted (shift counts only promoted).
    Bin(BOp, Box<Expr>, Box<Expr>),
    /// Operands of one type (integer or pointer); gives int.
    Cmp(COp, Box<Expr>, Box<Expr>),
    LogAnd(Box<Expr>, Box<Expr>),
    LogOr(Box<Expr>, Box<Expr>),
    /// pointer + integer * size.
    PtrAdd(Box<Expr>, Box<Expr>, u32),
    /// (pointer - pointer) / size.
    PtrDiff(Box<Expr>, Box<Expr>, u32),
    Assign(Box<Expr>, Box<Expr>),
    /// lhs op= rhs, computed in the given type.
    OpAssign(OpA, Box<Expr>, Box<Expr>, CType),
    /// ++/-- (delta is +-1, or +-size for pointers).
    IncDec { pre: bool, delta: i64, e: Box<Expr> },
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Comma(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>, Rc<FnType>),
    /// A member at a byte offset of a struct-typed expression.
    Member(Box<Expr>, u32),
    /// A bit-field of a struct-typed expression: its storage unit's byte
    /// offset and bits; the node's type is the field's value type.
    BitField(Box<Expr>, u32, BitField),
    /// `va_start(ap, last)`: the address of the variadic arguments (the
    /// function's hidden last parameter).
    VaStart,
    /// `va_arg(ap, T)` (`ap` an lvalue of type va_list): the argument of
    /// the promoted type at `ap`, after which `ap` moves past it; the
    /// node's type is T.
    VaArg(Box<Expr>, CType),
    /// Conversion to `ty`.
    Cast(Box<Expr>),
    /// Array or function designator used as a value: its address.
    Decay(Box<Expr>),
    Builtin(Builtin, Vec<Expr>),
}

/// One scalar (or struct copy) of an initialiser at a byte offset (a
/// bit-field: the bits of the storage unit there).
#[derive(Clone, Debug)]
pub struct InitEntry {
    pub off: u32,
    pub ty: CType,
    pub e: Expr,
    pub bf: Option<BitField>,
}

impl InitEntry {
    /// Bytes covered (a bit-field: its storage unit).
    pub fn bytes(&self, size_of: &dyn Fn(&CType) -> u32) -> u32 {
        match &self.bf {
            Some(b) => b.unit(),
            None => size_of(&self.ty),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub k: SK,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub enum SK {
    Empty,
    Expr(Expr),
    /// Local declarations with their initialisers (None: uninitialised).
    Decl(Vec<(u32, Option<Vec<InitEntry>>, Pos)>),
    Block(Vec<Stmt>, u32),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    For(Option<Box<Stmt>>, Option<Expr>, Option<Expr>, Box<Stmt>, u32),
    Switch(Expr, Box<Stmt>),
    Case(i64, Box<Stmt>),
    Default(Box<Stmt>),
    Break,
    Continue,
    Return(Option<Expr>),
    Goto(String),
    Label(String, Box<Stmt>),
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: CType,
    pub scope: u32,
    pub pos: Pos,
    pub param: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GKind {
    /// `extern T x;`
    Extern,
    /// `T x;` at file scope without an initialiser.
    Tentative,
    /// With an initialiser.
    Defined,
}

#[derive(Clone, Debug)]
pub struct GVar {
    /// TU-level name (static locals: `func.name.n`).
    pub name: String,
    pub ty: CType,
    pub internal: bool,
    pub kind: GKind,
    pub init: Option<Vec<InitEntry>>,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub struct FDecl {
    pub name: String,
    pub ty: Rc<FnType>,
    pub internal: bool,
    pub contract: Option<String>,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub struct FuncDef {
    pub name: String,
    pub ty: Rc<FnType>,
    pub internal: bool,
    /// Local indices of the parameters.
    pub params: Vec<u32>,
    pub locals: Vec<Local>,
    /// Parent of every lexical scope (scope 0 = the function body).
    pub scopes: Vec<u32>,
    pub body: Stmt,
    pub pos: Pos,
    /// Position of the closing brace.
    pub end: Pos,
}

/// One translation unit.
#[derive(Clone, Debug, Default)]
pub struct Tu {
    pub structs: Vec<StructDef>,
    pub enums: Vec<EnumDef>,
    pub strings: Vec<Vec<u8>>,
    pub globals: Vec<GVar>,
    pub funcs: Vec<FuncDef>,
    pub fdecls: Vec<FDecl>,
    /// `extern T name __at(addr);`: variables at a known address (the
    /// Kit's tables), whose address is a constant to the compiler.
    pub at: std::collections::HashMap<String, u16>,
    /// `__bank(n)` after a function's or a global's declarator (zxc's,
    /// M8): placed in 128K RAM bank n.
    pub bank: std::collections::HashMap<String, u8>,
    /// Functions declared `__attribute__((noinline))` or `__noinline`
    /// (zxc's, M7.1): never inlined.
    pub noinline: std::collections::HashSet<String>,
    /// Functions declared `__attribute__((used))` or `__used` (M12a: kept
    /// when nothing references them)
    pub used: std::collections::HashSet<String>,
    /// Functions declared `__attribute__((cold))` or `__cold` (zxc's,
    /// M11): rarely run, compact code under `[compile] compact = "cold"`.
    pub cold: std::collections::HashSet<String>,
}
