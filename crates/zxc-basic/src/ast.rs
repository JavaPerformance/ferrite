//! The syntax tree.

use zxc_ir::Loc;

/// A declared type name (`AS ...`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeName {
    Byte,
    UByte,
    Integer,
    UInteger,
    Long,
    ULong,
    Fixed,
    Float,
    String,
    /// A TYPE record (its name, interned: `type_ident`).
    Record(u32),
    /// `name PTR`: the address of a record (a zxc extension).
    RecPtr(u32),
}

/// Interned TYPE names (TypeName stays `Copy`).
static TYPE_NAMES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// The id of a TYPE name as spelled.
pub fn type_id(name: &str) -> u32 {
    let mut v = TYPE_NAMES.lock().unwrap();
    match v.iter().position(|n| n == name) {
        Some(i) => i as u32,
        None => {
            v.push(name.to_string());
            v.len() as u32 - 1
        }
    }
}

/// The name of an interned TYPE.
pub fn type_ident(id: u32) -> String {
    TYPE_NAMES.lock().unwrap().get(id as usize).cloned().unwrap_or_default()
}

/// One field of a TYPE.
#[derive(Clone, Debug, PartialEq)]
pub struct TField {
    pub name: String,
    pub bounds: Option<Vec<(Option<Expr>, Expr)>>,
    pub ty: TypeName,
    pub loc: Loc,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// An integer literal (exact; typed by its value).
    Int(i64, Loc),
    /// A literal with a fraction or exponent (text kept for ROM-exact
    /// conversion).
    Float(f64, Loc),
    Str(Vec<u8>, Loc),
    /// A name: a variable, a constant, a function without arguments.
    Name(String, Loc),
    /// `name(args)`: an array element, a function call, a string
    /// character (resolved by the checker).
    Index(String, Vec<Arg>, Loc),
    /// `x.field` or `x.field(i, ...)`: a field of a record (or of the
    /// record a PTR points at).
    Field(Box<Expr>, String, Vec<Arg>, Loc),
    /// `x(a TO b)`, `x(TO b)`, `x(a TO)`: a string slice.
    Slice(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>, Loc),
    Unary(UnOp, Box<Expr>, Loc),
    Binary(BinOp, Box<Expr>, Box<Expr>, Loc),
    /// `@name`, `@name(i, j)`.
    AddrOf(Box<Expr>, Loc),
    /// `CAST(type, x)`.
    Cast(TypeName, Box<Expr>, Loc),
    /// `PEEK(addr)` / `PEEK(type, addr)`.
    Peek(Option<TypeName>, Box<Expr>, Loc),
}

impl BinOp {
    /// The operator as written.
    pub fn text(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "MOD",
            BinOp::Pow => "^",
            BinOp::Eq => "=",
            BinOp::Ne => "<>",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "AND",
            BinOp::Or => "OR",
            BinOp::Xor => "XOR",
            BinOp::BAnd => "bAND",
            BinOp::BOr => "bOR",
            BinOp::BXor => "bXOR",
            BinOp::Shl => "SHL",
            BinOp::Shr => "SHR",
        }
    }
}

impl Expr {
    /// The expression as source text (for messages; parentheses where
    /// an operand is itself an operation).
    pub fn text(&self) -> String {
        fn args(a: &[Arg]) -> String {
            let v: Vec<String> = a
                .iter()
                .map(|a| match a {
                    Arg::E(e) => e.text(),
                    Arg::Range(x, y) => format!(
                        "{}TO{}",
                        x.as_ref().map_or(String::new(), |e| e.text() + " "),
                        y.as_ref().map_or(String::new(), |e| " ".to_string() + &e.text())
                    ),
                })
                .collect();
            v.join(", ")
        }
        fn operand(e: &Expr) -> String {
            match e {
                Expr::Binary(..) => format!("({})", e.text()),
                _ => e.text(),
            }
        }
        match self {
            Expr::Int(n, _) => n.to_string(),
            Expr::Float(f, _) => f.to_string(),
            Expr::Str(s, _) => format!("\"{}\"", String::from_utf8_lossy(s)),
            Expr::Name(n, _) => n.clone(),
            Expr::Index(n, a, _) => format!("{n}({})", args(a)),
            Expr::Field(b, f, a, _) if a.is_empty() => format!("{}.{f}", b.text()),
            Expr::Field(b, f, a, _) => format!("{}.{f}({})", b.text(), args(a)),
            Expr::Slice(b, x, y, _) => format!(
                "{}({}TO{})",
                b.text(),
                x.as_ref().map_or(String::new(), |e| e.text() + " "),
                y.as_ref().map_or(String::new(), |e| " ".to_string() + &e.text())
            ),
            Expr::Unary(UnOp::Neg, e, _) => format!("-{}", operand(e)),
            Expr::Unary(UnOp::Plus, e, _) => format!("+{}", operand(e)),
            Expr::Unary(UnOp::Not, e, _) => format!("NOT {}", operand(e)),
            Expr::Unary(UnOp::BNot, e, _) => format!("bNOT {}", operand(e)),
            Expr::Binary(op, a, b, _) => format!("{} {} {}", operand(a), op.text(), operand(b)),
            Expr::AddrOf(e, _) => format!("@{}", e.text()),
            Expr::Cast(_, e, _) => format!("CAST(..., {})", e.text()),
            Expr::Peek(_, e, _) => format!("PEEK({})", e.text()),
        }
    }

    pub fn loc(&self) -> Loc {
        match self {
            Expr::Int(_, l)
            | Expr::Float(_, l)
            | Expr::Str(_, l)
            | Expr::Name(_, l)
            | Expr::Index(_, _, l)
            | Expr::Field(_, _, _, l)
            | Expr::Slice(_, _, _, l)
            | Expr::Unary(_, _, l)
            | Expr::Binary(_, _, _, l)
            | Expr::AddrOf(_, l)
            | Expr::Cast(_, _, l)
            | Expr::Peek(_, _, l) => *l,
        }
    }
}

/// An argument inside `name(...)`: an expression or a slice range.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    E(Expr),
    /// `a TO b` with either side optional.
    Range(Option<Expr>, Option<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Plus,
    Not,
    BNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Xor,
    BAnd,
    BOr,
    BXor,
    Shl,
    Shr,
}

/// Something assigned to.
#[derive(Clone, Debug, PartialEq)]
pub struct LValue {
    pub name: String,
    pub args: Vec<Arg>,
    pub loc: Loc,
    /// `.field(args)` after the name: a record field.
    pub path: Vec<(String, Vec<Arg>, Loc)>,
}

impl LValue {
    pub fn new(name: String, args: Vec<Arg>, loc: Loc) -> LValue {
        LValue { name, args, loc, path: Vec::new() }
    }

    /// The target as an expression (`a(i).x.y`).
    pub fn expr(&self) -> Expr {
        let mut e = if self.args.is_empty() { Expr::Name(self.name.clone(), self.loc) } else { Expr::Index(self.name.clone(), self.args.clone(), self.loc) };
        for (f, a, l) in &self.path {
            e = Expr::Field(Box::new(e), f.clone(), a.clone(), *l);
        }
        e
    }
}

/// One variable of a `DIM`.
#[derive(Clone, Debug, PartialEq)]
pub struct DimVar {
    pub name: String,
    /// Array bounds per dimension: (lower, upper); `lower` None = the
    /// array base.
    pub bounds: Option<Vec<(Option<Expr>, Expr)>>,
    pub loc: Loc,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Init {
    Expr(Expr),
    /// `=> { ... }` (nested for more dimensions).
    List(Vec<Init>, Loc),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dim {
    pub vars: Vec<DimVar>,
    pub ty: Option<TypeName>,
    pub init: Option<Init>,
    pub at: Option<Expr>,
    /// `DIM x AS T AT "label"`-style externs (Ferrite's `DECLARE EXTERN`).
    pub at_label: Option<String>,
    /// `DIM DYNAMIC`: arrays whose bounds REDIM may change (a zxc
    /// extension; arrays with bounds known only at run time are dynamic
    /// too).
    pub dynamic: bool,
}

/// LOAD, SAVE or VERIFY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapeOp {
    Load,
    Save,
    Verify,
}

/// What a tape statement moves.
#[derive(Clone, Debug, PartialEq)]
pub enum TapeData {
    /// `CODE [start[, length]]`.
    Code(Option<Expr>, Option<Expr>),
    /// `SCREEN$`.
    Screen,
}

/// The ZX Printer statements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrinterOp {
    Lprint,
    Llist,
    Copy,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PrintItem {
    Expr(Expr),
    /// `;`
    Semi,
    /// `,`
    Comma,
    At(Expr, Expr),
    Tab(Expr),
    /// INK/PAPER/BRIGHT/FLASH/INVERSE/OVER inside PRINT (temporary).
    Attr(Attr, Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attr {
    Ink,
    Paper,
    Bright,
    Flash,
    Inverse,
    Over,
    Bold,
    Italic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Graphic {
    Plot,
    Draw,
    Circle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopKind {
    For,
    While,
    Do,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    Dim(Dim, Loc),
    Const(String, Option<TypeName>, Expr, Loc),
    Let(LValue, Expr, Loc),
    If(Vec<(Expr, Vec<Stmt>)>, Option<Vec<Stmt>>, Loc),
    For { var: LValue, from: Expr, to: Expr, step: Option<Expr>, body: Vec<Stmt>, next_loc: Loc, loc: Loc },
    While(Expr, Vec<Stmt>, Loc),
    /// DO [WHILE|UNTIL c] ... LOOP [WHILE|UNTIL c]: (until?, cond).
    Do { pre: Option<(bool, Expr)>, post: Option<(bool, Expr)>, body: Vec<Stmt>, end_loc: Loc, loc: Loc },
    Exit(LoopKind, Loc),
    Continue(LoopKind, Loc),
    Goto(String, Loc),
    Gosub(String, Loc),
    /// `ON n GOTO|GOSUB a, b, ...`: (n, gosub?, targets).
    On(Expr, bool, Vec<String>, Loc),
    Return(Option<Expr>, Loc),
    /// A label (`name:` or a line number) here.
    Label(String, Loc),
    /// A SUB (or FUNCTION) called as a statement.
    Call(String, Vec<Arg>, Loc),
    Print(Vec<PrintItem>, Loc),
    /// INK n etc. as statements (permanent).
    Attr(Attr, Expr, Loc),
    Cls(Loc),
    Border(Expr, Loc),
    Pause(Expr, Loc),
    Beep(Expr, Expr, Loc),
    Poke(Option<TypeName>, Expr, Expr, Loc),
    Out(Expr, Expr, Loc),
    Randomize(Option<Expr>, Loc),
    End(Option<Expr>, Loc),
    Stop(Loc),
    Asm(Vec<(String, Loc)>, Loc),
    /// `#pragma` (name, value).
    Pragma(String, String, Loc),
    /// A feature of a later milestone: (feature key), parsed over.
    Unsupported(&'static str, Loc),
    /// `DATA a, b, ...`.
    Data(Vec<Expr>, Loc),
    /// `PLOT [colours;] x, y`, `DRAW [colours;] dx, dy [, angle]`,
    /// `CIRCLE [colours;] x, y, r`: the temporary colour items, then the
    /// numbers.
    Graphics(Graphic, Vec<(Attr, Expr)>, Vec<Expr>, Loc),
    /// `READ a, b(i), ...`.
    Read(Vec<LValue>, Loc),
    /// `RESTORE [label]`.
    Restore(Option<String>, Loc),
    /// `TYPE name ... END TYPE`: a record type.
    TypeDecl(String, Vec<TField>, Loc),
    /// `REDIM [PRESERVE] a(bounds), ...` (a zxc extension).
    Redim(bool, Vec<DimVar>, Loc),
    /// `ERASE a, ...` (a zxc extension).
    Erase(Vec<(String, Loc)>, Loc),
    /// `LOAD|SAVE|VERIFY name CODE [start[, length]] | SCREEN$` (through
    /// the ROM: the `rom` profile).
    Tape(TapeOp, Expr, TapeData, Loc),
    /// `LPRINT items`, `LLIST`, `COPY` (the ZX Printer through the ROM).
    Printer(PrinterOp, Vec<PrintItem>, Loc),
}

impl Stmt {
    pub fn loc(&self) -> Loc {
        match self {
            Stmt::Dim(_, l)
            | Stmt::Const(_, _, _, l)
            | Stmt::Let(_, _, l)
            | Stmt::If(_, _, l)
            | Stmt::While(_, _, l)
            | Stmt::Exit(_, l)
            | Stmt::Continue(_, l)
            | Stmt::Goto(_, l)
            | Stmt::Gosub(_, l)
            | Stmt::On(_, _, _, l)
            | Stmt::Return(_, l)
            | Stmt::Label(_, l)
            | Stmt::Call(_, _, l)
            | Stmt::Print(_, l)
            | Stmt::Attr(_, _, l)
            | Stmt::Cls(l)
            | Stmt::Border(_, l)
            | Stmt::Pause(_, l)
            | Stmt::Beep(_, _, l)
            | Stmt::Poke(_, _, _, l)
            | Stmt::Out(_, _, l)
            | Stmt::Randomize(_, l)
            | Stmt::End(_, l)
            | Stmt::Stop(l)
            | Stmt::Asm(_, l)
            | Stmt::Pragma(_, _, l)
            | Stmt::Unsupported(_, l)
            | Stmt::TypeDecl(_, _, l)
            | Stmt::Data(_, l)
            | Stmt::Graphics(_, _, _, l)
            | Stmt::Read(_, l)
            | Stmt::Restore(_, l)
            | Stmt::Redim(_, _, l)
            | Stmt::Erase(_, l)
            | Stmt::Tape(_, _, _, l)
            | Stmt::Printer(_, _, l) => *l,
            Stmt::For { loc, .. } | Stmt::Do { loc, .. } => *loc,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conv {
    Default,
    Fastcall,
    Stdcall,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Option<TypeName>,
    pub byref: bool,
    /// `a()`: an array parameter.
    pub array: bool,
    /// `= default`: an optional parameter.
    pub optional: bool,
    /// Its default value.
    pub default: Option<Expr>,
    pub loc: Loc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FuncDef {
    pub name: String,
    pub is_function: bool,
    pub params: Vec<Param>,
    /// FUNCTION's `AS` type (`None`: not written; a SUB has none).
    pub ret: Option<TypeName>,
    /// The name had a `$` (a String function).
    pub dollar: bool,
    pub conv: Conv,
    pub body: Vec<Stmt>,
    pub loc: Loc,
    pub end_loc: Loc,
}

/// `DECLARE SUB/FUNCTION ...` (a forward declaration, or with Ferrite's
/// `CONTRACT "..."` an asm routine called through its contract).
#[derive(Clone, Debug, PartialEq)]
pub struct Declare {
    pub name: String,
    pub is_function: bool,
    pub params: Vec<Param>,
    pub ret: Option<TypeName>,
    pub dollar: bool,
    pub conv: Conv,
    pub contract: Option<String>,
    pub loc: Loc,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Stmt(Stmt),
    Func(FuncDef),
    Declare(Declare),
    /// `DECLARE EXTERN name[(bounds)] AS type AT "label"` (Ferrite): data
    /// at a label; with bounds an array (a Kit table).
    Extern(String, Option<Vec<(Option<Expr>, Expr)>>, TypeName, String, Loc),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub items: Vec<Item>,
    /// A library include was skipped (an unsupported feature): names it
    /// would define are unknown, which is part of that gap.
    pub missing_library: bool,
}

impl Program {
    /// Does any statement (in the main program, SUBs and FUNCTIONs, at
    /// any depth) satisfy `f`?
    pub fn any_stmt(&self, f: &dyn Fn(&Stmt) -> bool) -> bool {
        fn walk(stmts: &[Stmt], f: &dyn Fn(&Stmt) -> bool) -> bool {
            stmts.iter().any(|s| {
                f(s) || match s {
                    Stmt::If(arms, els, _) => arms.iter().any(|(_, b)| walk(b, f)) || els.as_ref().is_some_and(|b| walk(b, f)),
                    Stmt::For { body, .. } | Stmt::While(_, body, _) | Stmt::Do { body, .. } => walk(body, f),
                    _ => false,
                }
            })
        }
        self.items.iter().any(|it| match it {
            Item::Stmt(s) => walk(std::slice::from_ref(s), f),
            Item::Func(d) => walk(&d.body, f),
            _ => false,
        })
    }
}
