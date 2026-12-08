//! AST to LLVM IR: one resumable function for the whole program.
//!
//! Every statement is a basic block. The function starts with a dispatch
//! on `rt.resume`, so it can return at any loop back-edge (when the time
//! budget is used up) or wait point (PAUSE, BEEP, INPUT) and continue there
//! on the next call. Numeric variables live in a block of f64 slots passed
//! as a `noalias` pointer, so LLVM keeps them in registers inside loops;
//! strings, arrays, the screen and everything else are runtime calls.

use std::collections::HashMap;
use std::mem::offset_of;

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;
use inkwell::intrinsics::Intrinsic;
use inkwell::module::{Linkage, Module};
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{CodeModel, InitializationConfig, RelocMode, Target, TargetMachine};
use inkwell::types::{BasicMetadataTypeEnum, BasicTypeEnum, FloatType, IntType, PointerType};
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FloatValue, FunctionValue, IntValue, PointerValue};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate, OptimizationLevel};

use crate::eval::{numfn_code, pi};
use crate::num::op;
use crate::parse::*;
use crate::rt::*;
use crate::CompileError;

pub const RET_RUNNING: u32 = 0;
pub const RET_WAITING: u32 = 1;
pub const RET_FINISHED: u32 = 2;

pub type EntryFn = unsafe extern "C" fn(*mut Rt, *mut f64) -> u32;

/// The compiled code (owns the LLVM context and execution engine).
pub struct Jit {
    engine: Option<ExecutionEngine<'static>>,
    module: Option<Module<'static>>,
    context: *mut Context,
    pub entry: EntryFn,
}

impl Drop for Jit {
    fn drop(&mut self) {
        self.engine.take();
        self.module.take();
        // SAFETY: created by Box::leak in compile; nothing borrows it now.
        unsafe { drop(Box::from_raw(self.context)) };
    }
}

// SAFETY: the context, module and engine are only used through `&mut`
// Program; nothing is shared between threads.
unsafe impl Send for Jit {}

/// Layout of the numeric variable block.
#[derive(Clone, Debug)]
pub struct Layout {
    pub n_num: usize,
    /// Per letter: index of its FOR record.
    pub for_index: [Option<usize>; 26],
    pub n_for: usize,
}

impl Layout {
    pub fn new(syms: &Symbols) -> Layout {
        let mut for_index = [None; 26];
        let mut n = 0;
        for l in 0..26 {
            if syms.for_letters[l] {
                for_index[l] = Some(n);
                n += 1;
            }
        }
        Layout { n_num: syms.num_names.len(), for_index, n_for: n }
    }
    pub fn total(&self) -> usize {
        self.n_num + 3 * self.n_for
    }
    pub fn limit(&self, k: usize) -> usize {
        self.n_num + 3 * k
    }
    pub fn step(&self, k: usize) -> usize {
        self.n_num + 3 * k + 1
    }
    pub fn label(&self, k: usize) -> usize {
        self.n_num + 3 * k + 2
    }
}

/// What compiling produces besides the code.
pub struct CompiledInfo {
    pub positions: Vec<(u16, u8)>,
    pub line_first_id: Vec<u32>,
    pub lits: Vec<Vec<u8>>,
    pub layout: Layout,
}

struct RtFns<'ctx> {
    map: HashMap<&'static str, FunctionValue<'ctx>>,
}

struct Gen<'a, 'ctx> {
    c: &'ctx Context,
    m: &'a Module<'ctx>,
    b: Builder<'ctx>,
    ab: Builder<'ctx>,
    prog: &'a Program,
    exact: bool,
    f64t: FloatType<'ctx>,
    i32t: IntType<'ctx>,
    i64t: IntType<'ctx>,
    i8t: IntType<'ctx>,
    ptrt: PointerType<'ctx>,
    rtf: RtFns<'ctx>,
    cur_fn: FunctionValue<'ctx>,
    rt: PointerValue<'ctx>,
    vars: PointerValue<'ctx>,
    stmt_bb: Vec<Vec<BasicBlock<'ctx>>>,
    stmt_k: Vec<Vec<u32>>,
    positions: Vec<(u16, u8)>,
    resume: Vec<(u32, BasicBlock<'ctx>)>,
    next_id: u32,
    end_bb: HashMap<u32, (u32, BasicBlock<'ctx>)>,
    err_bb: HashMap<u32, BasicBlock<'ctx>>,
    cur_k: u32,
    dispatch: Option<BasicBlock<'ctx>>,
    /// Inside a DEF FN function: the early-return block and parameters.
    fn_ret: Option<BasicBlock<'ctx>>,
    fn_nparams: Vec<Option<FloatValue<'ctx>>>,
    fn_sparam_index: Vec<Option<u32>>,
    fn_funcs: HashMap<usize, FunctionValue<'ctx>>,
    pending_fns: Vec<usize>,
    lits: Vec<Vec<u8>>,
    lit_index: HashMap<Vec<u8>, u32>,
    layout: Layout,
    errors: Vec<CompileError>,
    kinds_cache: HashMap<Vec<u8>, PointerValue<'ctx>>,
    for_sites: Vec<Vec<(BasicBlock<'ctx>, u32)>>,
}

const HDR_ERR: u64 = offset_of!(RtHeader, err) as u64;
const HDR_RESUME: u64 = offset_of!(RtHeader, resume) as u64;
const HDR_BUDGET: u64 = offset_of!(RtHeader, budget) as u64;
const HDR_ARRAYS: u64 = offset_of!(RtHeader, arrays) as u64;
const DESC_SIZE: u64 = std::mem::size_of::<NumArrayDesc>() as u64;
const DESC_DATA: u64 = offset_of!(NumArrayDesc, data) as u64;
const DESC_DIMS: u64 = offset_of!(NumArrayDesc, dims) as u64;
const DESC_NDIMS: u64 = offset_of!(NumArrayDesc, ndims) as u64;

macro_rules! rt_table {
    ($($name:ident : ($($arg:ident),*) -> $ret:ident),* $(,)?) => {
        fn rt_decls() -> Vec<(&'static str, Vec<char>, char, usize)> {
            vec![$((stringify!($name), vec![$(rt_table!(@t $arg)),*], rt_table!(@t $ret), crate::ffi::$name as *const () as usize)),*]
        }
    };
    (@t p) => { 'p' };
    (@t f) => { 'f' };
    (@t i) => { 'i' };
    (@t v) => { 'v' };
}

rt_table! {
    rt_check: (p) -> i,
    rt_error_at: (p, i) -> v,
    rt_finish_ok: (p, i) -> v,
    rt_goto_target: (p, f) -> i,
    rt_gosub: (p, i) -> v,
    rt_return: (p) -> i,
    rt_run: (p, p) -> v,
    rt_clear: (p, p, f) -> v,
    rt_restore: (p, f) -> v,
    rt_randomize: (p, f) -> v,
    rt_rnd: (p) -> f,
    rt_fp_bin: (p, i, f, f) -> f,
    rt_fp_un: (p, i, f) -> f,
    rt_fp_exact: (p, i, f, f) -> f,
    rt_peek: (p, f) -> f,
    rt_in: (p, f) -> f,
    rt_poke: (p, f, f) -> v,
    rt_out: (p, f, f) -> v,
    rt_point: (p, f, f) -> f,
    rt_attr: (p, f, f) -> f,
    rt_s_lit: (p, i) -> v,
    rt_s_var: (p, i, p, i, p) -> v,
    rt_s_slice: (p, p, i, p) -> v,
    rt_s_assign: (p, i, p, i, p) -> v,
    rt_s_concat: (p) -> v,
    rt_s_and: (p, f) -> v,
    rt_s_cmp: (p, i) -> f,
    rt_s_len: (p) -> f,
    rt_s_code: (p) -> f,
    rt_s_val: (p, p) -> f,
    rt_s_vals: (p, p) -> v,
    rt_s_usr: (p) -> f,
    rt_s_str: (p, f) -> v,
    rt_s_chr: (p, f) -> v,
    rt_s_inkey: (p) -> v,
    rt_s_screen: (p, f, f) -> v,
    rt_s_drop: (p) -> v,
    rt_fn_enter: (p, i) -> v,
    rt_fn_leave: (p) -> v,
    rt_s_param: (p, i) -> v,
    rt_dim_num: (p, i, p, i) -> v,
    rt_dim_str: (p, i, p, i) -> v,
    rt_read_num: (p, p) -> f,
    rt_read_str: (p, p) -> v,
    rt_print_begin: (p) -> v,
    rt_print_num: (p, f) -> v,
    rt_print_str: (p) -> v,
    rt_print_ctrl: (p, i) -> v,
    rt_print_at: (p, f, f) -> v,
    rt_print_tab: (p, f) -> v,
    rt_colour_temp: (p, i, f) -> v,
    rt_print_stream: (p, f) -> v,
    rt_colour_stmt: (p, i, f) -> v,
    rt_border: (p, f) -> v,
    rt_cls: (p) -> v,
    rt_class09: (p) -> v,
    rt_plot: (p, f, f) -> v,
    rt_draw: (p, f, f) -> v,
    rt_draw_arc: (p, f, f, f) -> v,
    rt_circle: (p, f, f, f) -> v,
    rt_beep: (p, f, f) -> v,
    rt_beep_wait: (p) -> i,
    rt_pause_start: (p, f) -> v,
    rt_pause_poll: (p) -> i,
    rt_input_begin: (p) -> v,
    rt_input_start: (p, i) -> v,
    rt_input_poll: (p, p) -> i,
    rt_input_end: (p) -> v,
    rt_input_target_num: (p, i) -> v,
    rt_input_target_arr: (p, i, p, i) -> v,
    rt_input_target_str: (p, i, p, i, p) -> v,
}

fn colour_index(c: Colour) -> u64 {
    match c {
        Colour::Ink => 0,
        Colour::Paper => 1,
        Colour::Flash => 2,
        Colour::Bright => 3,
        Colour::Inverse => 4,
        Colour::Over => 5,
    }
}

fn bin_code(o: BinOp) -> u32 {
    match o {
        BinOp::Add => op::ADD,
        BinOp::Sub => op::SUB,
        BinOp::Mul => op::MUL,
        BinOp::Div => op::DIV,
        BinOp::Pow => op::POW,
        BinOp::Eq => op::EQ,
        BinOp::Ne => op::NE,
        BinOp::Lt => op::LT,
        BinOp::Gt => op::GT,
        BinOp::Le => op::LE,
        BinOp::Ge => op::GE,
        BinOp::And => op::AND,
        BinOp::Or => op::OR,
    }
}

impl<'a, 'ctx> Gen<'a, 'ctx> {
    // ------------------------------------------------ small helpers

    fn cf(&self, v: f64) -> FloatValue<'ctx> {
        self.f64t.const_float(v)
    }

    fn ci(&self, v: u64) -> IntValue<'ctx> {
        self.i32t.const_int(v, false)
    }

    fn gep(&self, base: PointerValue<'ctx>, off: u64) -> PointerValue<'ctx> {
        if off == 0 {
            return base;
        }
        unsafe { self.b.build_gep(self.i8t, base, &[self.i64t.const_int(off, false)], "").unwrap() }
    }

    fn var_ptr(&self, slot: usize) -> PointerValue<'ctx> {
        self.gep(self.vars, slot as u64 * 8)
    }

    fn load_f(&self, p: PointerValue<'ctx>) -> FloatValue<'ctx> {
        self.b.build_load(self.f64t, p, "").unwrap().into_float_value()
    }

    fn store_f(&self, p: PointerValue<'ctx>, v: FloatValue<'ctx>) {
        self.b.build_store(p, v).unwrap();
    }

    fn load_i(&self, p: PointerValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_load(self.i32t, p, "").unwrap().into_int_value()
    }

    fn call(&self, name: &str, args: &[BasicMetadataValueEnum<'ctx>]) -> Option<BasicValueEnum<'ctx>> {
        let f = *self.rtf.map.get(name).unwrap_or_else(|| panic!("no runtime fn {name}"));
        let mut a: Vec<BasicMetadataValueEnum<'ctx>> = Vec::with_capacity(args.len() + 1);
        a.push(self.rt.into());
        a.extend_from_slice(args);
        match self.b.build_call(f, &a, "").unwrap().try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => Some(v),
            _ => None,
        }
    }

    fn call_f(&self, name: &str, args: &[BasicMetadataValueEnum<'ctx>]) -> FloatValue<'ctx> {
        self.call(name, args).unwrap().into_float_value()
    }

    fn call_i(&self, name: &str, args: &[BasicMetadataValueEnum<'ctx>]) -> IntValue<'ctx> {
        self.call(name, args).unwrap().into_int_value()
    }

    fn intrinsic(&self, name: &str, args: &[BasicMetadataValueEnum<'ctx>]) -> FloatValue<'ctx> {
        let i = Intrinsic::find(name).unwrap();
        let f = i.get_declaration(self.m, &[self.f64t.into()]).unwrap();
        match self.b.build_call(f, args, "").unwrap().try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => v.into_float_value(),
            _ => unreachable!(),
        }
    }

    fn new_bb(&self, name: &str) -> BasicBlock<'ctx> {
        self.c.append_basic_block(self.cur_fn, name)
    }

    /// Continue code generation in a fresh (possibly unreachable) block.
    fn dead(&self) {
        let bb = self.new_bb("dead");
        self.b.position_at_end(bb);
    }

    fn br(&self, bb: BasicBlock<'ctx>) {
        self.b.build_unconditional_branch(bb).unwrap();
    }

    fn alloc_id(&mut self, bb: BasicBlock<'ctx>) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.resume.push((id, bb));
        id
    }

    // ------------------------------------------------ errors

    fn err_target(&mut self) -> BasicBlock<'ctx> {
        if let Some(r) = self.fn_ret {
            return r;
        }
        let k = self.cur_k;
        if let Some(&bb) = self.err_bb.get(&k) {
            return bb;
        }
        let save = self.b.get_insert_block().unwrap();
        let bb = self.new_bb("err");
        self.b.position_at_end(bb);
        self.call("rt_error_at", &[self.ci(k as u64).into()]);
        self.b.build_return(Some(&self.ci(RET_FINISHED as u64))).unwrap();
        self.b.position_at_end(save);
        self.err_bb.insert(k, bb);
        bb
    }

    /// Report `code` now.
    fn fail(&mut self, code: u8) {
        let p = self.gep(self.rt, HDR_ERR);
        self.b.build_store(p, self.ci(code as u64 + 1)).unwrap();
        let t = self.err_target();
        self.br(t);
        self.dead();
    }

    /// Report `code` if `cond`.
    fn guard(&mut self, cond: IntValue<'ctx>, code: u8) {
        let bad = self.new_bb("bad");
        let ok = self.new_bb("ok");
        self.b.build_conditional_branch(cond, bad, ok).unwrap();
        self.b.position_at_end(bad);
        self.fail(code);
        self.br(ok);
        self.b.position_at_end(ok);
    }

    /// Branch to the error exit if a runtime call reported an error.
    fn check(&mut self) {
        let p = self.gep(self.rt, HDR_ERR);
        let e = self.load_i(p);
        let c = self.b.build_int_compare(IntPredicate::NE, e, self.ci(0), "").unwrap();
        let t = self.err_target();
        let ok = self.new_bb("ok");
        self.b.build_conditional_branch(c, t, ok).unwrap();
        self.b.position_at_end(ok);
    }

    fn range_check(&mut self, v: FloatValue<'ctx>) {
        let a = self.intrinsic("llvm.fabs", &[v.into()]);
        let c = self.b.build_float_compare(FloatPredicate::UGT, a, self.cf(crate::num::MAX), "").unwrap();
        self.guard(c, E_NUMBER_TOO_BIG);
    }

    fn unsupported(&mut self, what: &str) {
        let (line, stmt) = self.positions[self.cur_k as usize];
        self.errors.push(CompileError { line, statement: stmt, message: format!("{what} not supported natively") });
    }

    // ------------------------------------------------ control flow

    fn suspend(&self, id: IntValue<'ctx>, code: u32) {
        let p = self.gep(self.rt, HDR_RESUME);
        self.b.build_store(p, id).unwrap();
        self.b.build_return(Some(&self.ci(code as u64))).unwrap();
    }

    /// A jump that may loop: count it against the budget, maybe return.
    fn back_edge(&mut self, target: BasicBlock<'ctx>, id: IntValue<'ctx>) {
        let bp = self.gep(self.rt, HDR_BUDGET);
        let b0 = self.load_i(bp);
        let b1 = self.b.build_int_sub(b0, self.ci(1), "").unwrap();
        self.b.build_store(bp, b1).unwrap();
        let low = self.b.build_int_compare(IntPredicate::SLE, b1, self.ci(0), "").unwrap();
        let chk = self.new_bb("check");
        self.b.build_conditional_branch(low, chk, target).unwrap();
        self.b.position_at_end(chk);
        let r = self.call_i("rt_check", &[]);
        let brk = self.new_bb("break");
        let s1 = self.new_bb("susp_run");
        let s2 = self.new_bb("susp_wait");
        self.b.build_switch(r, target, &[(self.ci(1), s1), (self.ci(2), s2), (self.ci(3), brk)]).unwrap();
        self.b.position_at_end(s1);
        self.suspend(id, RET_RUNNING);
        self.b.position_at_end(s2);
        self.suspend(id, RET_WAITING);
        self.b.position_at_end(brk);
        self.fail(E_BREAK);
        self.b.build_unreachable().unwrap();
        self.dead();
    }

    fn stmt_id(&self, k: u32) -> u32 {
        k + 1
    }

    /// The OK report after statement k (falling off the end).
    fn end_after(&mut self, k: u32) -> (u32, BasicBlock<'ctx>) {
        if let Some(&v) = self.end_bb.get(&k) {
            return v;
        }
        let save = self.b.get_insert_block().unwrap();
        let bb = self.new_bb("end");
        self.b.position_at_end(bb);
        self.call("rt_finish_ok", &[self.ci(k as u64).into()]);
        self.b.build_return(Some(&self.ci(RET_FINISHED as u64))).unwrap();
        self.b.position_at_end(save);
        let id = self.alloc_id(bb);
        self.end_bb.insert(k, (id, bb));
        (id, bb)
    }

    /// Block and resume id of the statement following (li, si).
    fn next_of(&mut self, li: usize, si: usize) -> (u32, BasicBlock<'ctx>) {
        let line = &self.prog.lines[li];
        if si + 1 < line.stmts.len() {
            let k = self.stmt_k[li][si + 1];
            return (self.stmt_id(k), self.stmt_bb[li][si + 1]);
        }
        self.line_end(li, si)
    }

    /// After the end of line li (reached from statement si).
    fn line_end(&mut self, li: usize, si: usize) -> (u32, BasicBlock<'ctx>) {
        if li + 1 < self.prog.lines.len() {
            let k = self.stmt_k[li + 1][0];
            return (self.stmt_id(k), self.stmt_bb[li + 1][0]);
        }
        let k = self.stmt_k[li][si];
        self.end_after(k)
    }

    /// Target of a jump to a statement position (NEXT search results).
    fn pos_target(&mut self, p: Pos) -> Option<(u32, BasicBlock<'ctx>)> {
        let n = self.prog.lines[p.line].stmts.len();
        let s = p.stmt as usize;
        if s >= 1 && s <= n {
            let k = self.stmt_k[p.line][s - 1];
            return Some((self.stmt_id(k), self.stmt_bb[p.line][s - 1]));
        }
        if s == n + 1 {
            return Some(self.line_end(p.line, n - 1));
        }
        None
    }

    // ------------------------------------------------ numbers

    fn undef_check(&mut self, v: FloatValue<'ctx>) {
        let bits = self.b.build_bit_cast(v, self.i64t, "").unwrap().into_int_value();
        let c = self.b.build_int_compare(IntPredicate::EQ, bits, self.i64t.const_int(UNDEF_BITS, false), "").unwrap();
        self.guard(c, E_VAR_NOT_FOUND);
    }

    fn bool_f(&self, c: IntValue<'ctx>) -> FloatValue<'ctx> {
        self.b.build_select(c, self.cf(1.0), self.cf(0.0), "").unwrap().into_float_value()
    }

    /// FIND-INT2 inline: the rounded value as i32, report B if outside.
    fn find_int2(&mut self, x: FloatValue<'ctx>) -> IntValue<'ctx> {
        let h = self.b.build_float_add(x, self.cf(0.5), "").unwrap();
        let r = self.intrinsic("llvm.floor", &[h.into()]);
        let lo = self.b.build_float_compare(FloatPredicate::ULT, r, self.cf(0.0), "").unwrap();
        let hi = self.b.build_float_compare(FloatPredicate::UGT, r, self.cf(65535.0), "").unwrap();
        let bad = self.b.build_or(lo, hi, "").unwrap();
        self.guard(bad, E_INT_RANGE);
        self.b.build_float_to_signed_int(r, self.i32t, "").unwrap()
    }

    fn num(&mut self, e: &Expr) -> FloatValue<'ctx> {
        match e {
            Expr::Num(v) => self.cf(*v),
            Expr::NumVar(s) => {
                let v = self.load_f(self.var_ptr(*s as usize));
                self.undef_check(v);
                v
            }
            Expr::NumArr(a, subs) => {
                let p = self.arr_elem(*a, subs);
                self.load_f(p)
            }
            Expr::Neg(x) => {
                let v = self.num(x);
                self.b.build_float_neg(v, "").unwrap()
            }
            Expr::Not(x) => {
                let v = self.num(x);
                let c = self.b.build_float_compare(FloatPredicate::OEQ, v, self.cf(0.0), "").unwrap();
                self.bool_f(c)
            }
            Expr::Bin(o, a, b) => {
                let x = self.num(a);
                let y = self.num(b);
                self.binop(*o, x, y)
            }
            Expr::SBin(o, a, b) => {
                self.str(a);
                self.str(b);
                self.call_f("rt_s_cmp", &[self.ci(bin_code(*o) as u64).into()])
            }
            Expr::Fn(f, x) => {
                let v = self.num(x);
                self.numfn(*f, v)
            }
            Expr::StrNum(f, x) => {
                self.str(x);
                match f {
                    StrNumFn::Code => self.call_f("rt_s_code", &[]),
                    StrNumFn::Len => self.call_f("rt_s_len", &[]),
                    StrNumFn::Val => {
                        let r = self.call_f("rt_s_val", &[self.vars.into()]);
                        self.check();
                        r
                    }
                    StrNumFn::UsrStr => {
                        let r = self.call_f("rt_s_usr", &[]);
                        self.check();
                        r
                    }
                }
            }
            Expr::Rnd => self.call_f("rt_rnd", &[]),
            Expr::Pi => self.cf(pi()),
            Expr::Point(x, y) => {
                let a = self.num(x);
                let b = self.num(y);
                let r = self.call_f("rt_point", &[a.into(), b.into()]);
                self.check();
                r
            }
            Expr::Attr(x, y) => {
                let a = self.num(x);
                let b = self.num(y);
                let r = self.call_f("rt_attr", &[a.into(), b.into()]);
                self.check();
                r
            }
            Expr::Call(def, s, args) => self.fn_call(*def, *s, args).unwrap_or(self.cf(0.0)),
            Expr::Param(i, false) => self.fn_nparams.get(*i).copied().flatten().unwrap_or(self.cf(0.0)),
            _ => {
                self.fail(E_NONSENSE);
                self.cf(0.0)
            }
        }
    }

    fn binop(&mut self, o: BinOp, x: FloatValue<'ctx>, y: FloatValue<'ctx>) -> FloatValue<'ctx> {
        let cmp = |g: &Self, p: FloatPredicate| {
            let c = g.b.build_float_compare(p, x, y, "").unwrap();
            g.bool_f(c)
        };
        match o {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div if self.exact => self.exact_bin(o, x, y, "rt_fp_bin"),
            BinOp::Add => {
                let r = self.b.build_float_add(x, y, "").unwrap();
                self.range_check(r);
                r
            }
            BinOp::Sub => {
                let r = self.b.build_float_sub(x, y, "").unwrap();
                self.range_check(r);
                r
            }
            BinOp::Mul => {
                let r = self.b.build_float_mul(x, y, "").unwrap();
                self.range_check(r);
                r
            }
            BinOp::Div => {
                let z = self.b.build_float_compare(FloatPredicate::OEQ, y, self.cf(0.0), "").unwrap();
                self.guard(z, E_NUMBER_TOO_BIG);
                let r = self.b.build_float_div(x, y, "").unwrap();
                self.range_check(r);
                r
            }
            BinOp::Pow => {
                let r = self.call_f("rt_fp_bin", &[self.ci(op::POW as u64).into(), x.into(), y.into()]);
                self.check();
                r
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge if self.exact => {
                let c = self.exact_cmp(o, x, y, "rt_fp_bin");
                self.bool_f(c)
            }
            BinOp::Eq => cmp(self, FloatPredicate::OEQ),
            BinOp::Ne => cmp(self, FloatPredicate::UNE),
            BinOp::Lt => cmp(self, FloatPredicate::OLT),
            BinOp::Gt => cmp(self, FloatPredicate::OGT),
            BinOp::Le => cmp(self, FloatPredicate::OLE),
            BinOp::Ge => cmp(self, FloatPredicate::OGE),
            BinOp::And => {
                let nz = self.b.build_float_compare(FloatPredicate::UNE, y, self.cf(0.0), "").unwrap();
                self.b.build_select(nz, x, self.cf(0.0), "").unwrap().into_float_value()
            }
            BinOp::Or => {
                let nz = self.b.build_float_compare(FloatPredicate::UNE, y, self.cf(0.0), "").unwrap();
                self.b.build_select(nz, self.cf(1.0), x, "").unwrap().into_float_value()
            }
        }
    }

    fn is_int(&self, v: FloatValue<'ctx>) -> IntValue<'ctx> {
        let f = self.intrinsic("llvm.floor", &[v.into()]);
        self.b.build_float_compare(FloatPredicate::OEQ, f, v, "").unwrap()
    }

    /// An operation with the ROM's result: integers whose result fits 32
    /// bits are exact in both, so use f64 for them and the ROM's routine
    /// (`func`) otherwise.
    fn exact_bin(&mut self, o: BinOp, x: FloatValue<'ctx>, y: FloatValue<'ctx>, func: &str) -> FloatValue<'ctx> {
        let r = match o {
            BinOp::Add => self.b.build_float_add(x, y, "").unwrap(),
            BinOp::Sub => self.b.build_float_sub(x, y, "").unwrap(),
            BinOp::Mul => self.b.build_float_mul(x, y, "").unwrap(),
            _ => self.b.build_float_div(x, y, "").unwrap(),
        };
        let xi = self.is_int(x);
        let yi = self.is_int(y);
        let ri = if o == BinOp::Div { self.is_int(r) } else { self.b.build_and(xi, yi, "").unwrap() };
        let ar = self.intrinsic("llvm.fabs", &[r.into()]);
        let small = self.b.build_float_compare(FloatPredicate::OLT, ar, self.cf(4294967296.0), "").unwrap();
        let nz = self.b.build_float_compare(FloatPredicate::ONE, y, self.cf(0.0), "").unwrap();
        let mut ok = self.b.build_and(xi, yi, "").unwrap();
        ok = self.b.build_and(ok, ri, "").unwrap();
        ok = self.b.build_and(ok, small, "").unwrap();
        if o == BinOp::Div {
            ok = self.b.build_and(ok, nz, "").unwrap();
        }
        let fast = self.new_bb("intop");
        let slow = self.new_bb("romop");
        let join = self.new_bb("opj");
        self.b.build_conditional_branch(ok, fast, slow).unwrap();
        self.b.position_at_end(slow);
        let rv = self.call_f(func, &[self.ci(bin_code(o) as u64).into(), x.into(), y.into()]);
        self.check();
        let slow_end = self.b.get_insert_block().unwrap();
        self.br(join);
        self.b.position_at_end(fast);
        self.br(join);
        self.b.position_at_end(join);
        let phi = self.b.build_phi(self.f64t, "").unwrap();
        phi.add_incoming(&[(&r, fast), (&rv, slow_end)]);
        phi.as_basic_value().into_float_value()
    }

    /// A comparison with the ROM's result. The ROM subtracts, and its
    /// operand alignment rounds, so nearly equal values can compare equal;
    /// integers below 2^32 compare exactly, so f64 is used for them.
    fn exact_cmp(&mut self, o: BinOp, x: FloatValue<'ctx>, y: FloatValue<'ctx>, func: &str) -> IntValue<'ctx> {
        let p = match o {
            BinOp::Eq => FloatPredicate::OEQ,
            BinOp::Ne => FloatPredicate::UNE,
            BinOp::Lt => FloatPredicate::OLT,
            BinOp::Gt => FloatPredicate::OGT,
            BinOp::Le => FloatPredicate::OLE,
            _ => FloatPredicate::OGE,
        };
        let fast_c = self.b.build_float_compare(p, x, y, "").unwrap();
        let xi = self.is_int(x);
        let yi = self.is_int(y);
        let ax = self.intrinsic("llvm.fabs", &[x.into()]);
        let ay = self.intrinsic("llvm.fabs", &[y.into()]);
        let sx = self.b.build_float_compare(FloatPredicate::OLT, ax, self.cf(4294967296.0), "").unwrap();
        let sy = self.b.build_float_compare(FloatPredicate::OLT, ay, self.cf(4294967296.0), "").unwrap();
        let mut ok = self.b.build_and(xi, yi, "").unwrap();
        ok = self.b.build_and(ok, sx, "").unwrap();
        ok = self.b.build_and(ok, sy, "").unwrap();
        let fast = self.new_bb("intcmp");
        let slow = self.new_bb("romcmp");
        let join = self.new_bb("cmpj");
        self.b.build_conditional_branch(ok, fast, slow).unwrap();
        self.b.position_at_end(slow);
        let rv = self.call_f(func, &[self.ci(bin_code(o) as u64).into(), x.into(), y.into()]);
        self.check();
        let rc = self.b.build_float_compare(FloatPredicate::UNE, rv, self.cf(0.0), "").unwrap();
        let slow_end = self.b.get_insert_block().unwrap();
        self.br(join);
        self.b.position_at_end(fast);
        self.br(join);
        self.b.position_at_end(join);
        let phi = self.b.build_phi(self.c.bool_type(), "").unwrap();
        phi.add_incoming(&[(&fast_c, fast), (&rc, slow_end)]);
        phi.as_basic_value().into_int_value()
    }

    fn numfn(&mut self, f: NumFn, v: FloatValue<'ctx>) -> FloatValue<'ctx> {
        match f {
            NumFn::Int => self.intrinsic("llvm.floor", &[v.into()]),
            NumFn::Abs => self.intrinsic("llvm.fabs", &[v.into()]),
            NumFn::Sgn => {
                let pos = self.b.build_float_compare(FloatPredicate::OGT, v, self.cf(0.0), "").unwrap();
                let neg = self.b.build_float_compare(FloatPredicate::OLT, v, self.cf(0.0), "").unwrap();
                let t = self.b.build_select(neg, self.cf(-1.0), self.cf(0.0), "").unwrap().into_float_value();
                self.b.build_select(pos, self.cf(1.0), t, "").unwrap().into_float_value()
            }
            NumFn::Sqr if !self.exact => {
                let n = self.b.build_float_compare(FloatPredicate::OLT, v, self.cf(0.0), "").unwrap();
                self.guard(n, E_INVALID_ARG);
                self.intrinsic("llvm.sqrt", &[v.into()])
            }
            NumFn::Sin if !self.exact => self.intrinsic("llvm.sin", &[v.into()]),
            NumFn::Cos if !self.exact => self.intrinsic("llvm.cos", &[v.into()]),
            NumFn::Peek => {
                let r = self.call_f("rt_peek", &[v.into()]);
                self.check();
                r
            }
            NumFn::In => {
                let r = self.call_f("rt_in", &[v.into()]);
                self.check();
                r
            }
            NumFn::Usr => {
                self.unsupported("USR with a machine code address");
                self.cf(0.0)
            }
            _ => {
                let r = self.call_f("rt_fp_un", &[self.ci(numfn_code(f) as u64).into(), v.into()]);
                self.check();
                r
            }
        }
    }

    /// Address of a numeric array element (subscripts checked like
    /// STK-VAR: each in turn, then the count).
    fn arr_elem(&mut self, a: u8, subs: &[Expr]) -> PointerValue<'ctx> {
        let desc = self.gep(self.rt, HDR_ARRAYS + a as u64 * DESC_SIZE);
        let data = self.b.build_load(self.ptrt, self.gep(desc, DESC_DATA), "").unwrap().into_pointer_value();
        let isnull = self.b.build_is_null(data, "").unwrap();
        self.guard(isnull, E_VAR_NOT_FOUND);
        let ndims = self.load_i(self.gep(desc, DESC_NDIMS));
        let dims = self.b.build_load(self.ptrt, self.gep(desc, DESC_DIMS), "").unwrap().into_pointer_value();
        let mut idx = self.i64t.const_int(0, false);
        for (k, s) in subs.iter().enumerate() {
            let too_many = self.b.build_int_compare(IntPredicate::ULE, ndims, self.ci(k as u64), "").unwrap();
            self.guard(too_many, E_SUBSCRIPT);
            let x = self.num(s);
            let n = self.find_int2(x);
            let dp = unsafe { self.b.build_gep(self.i32t, dims, &[self.i64t.const_int(k as u64, false)], "").unwrap() };
            let d = self.load_i(dp);
            let z = self.b.build_int_compare(IntPredicate::EQ, n, self.ci(0), "").unwrap();
            let big = self.b.build_int_compare(IntPredicate::UGT, n, d, "").unwrap();
            let bad = self.b.build_or(z, big, "").unwrap();
            self.guard(bad, E_SUBSCRIPT);
            let d64 = self.b.build_int_z_extend(d, self.i64t, "").unwrap();
            let n64 = self.b.build_int_z_extend(n, self.i64t, "").unwrap();
            let n1 = self.b.build_int_sub(n64, self.i64t.const_int(1, false), "").unwrap();
            let m = self.b.build_int_mul(idx, d64, "").unwrap();
            idx = self.b.build_int_add(m, n1, "").unwrap();
        }
        let few = self.b.build_int_compare(IntPredicate::NE, ndims, self.ci(subs.len() as u64), "").unwrap();
        self.guard(few, E_SUBSCRIPT);
        unsafe { self.b.build_gep(self.f64t, data, &[idx], "").unwrap() }
    }

    // ------------------------------------------------ strings

    fn lit(&mut self, s: &[u8]) -> u32 {
        if let Some(&i) = self.lit_index.get(s) {
            return i;
        }
        let i = self.lits.len() as u32;
        self.lits.push(s.to_vec());
        self.lit_index.insert(s.to_vec(), i);
        i
    }

    fn alloca_f(&self, n: usize) -> PointerValue<'ctx> {
        let t = self.f64t.array_type(n.max(1) as u32);
        self.ab.build_alloca(t, "vals").unwrap()
    }

    fn kinds_global(&mut self, kinds: &[u8]) -> PointerValue<'ctx> {
        if kinds.is_empty() {
            return self.ptrt.const_null();
        }
        if let Some(&p) = self.kinds_cache.get(kinds) {
            return p;
        }
        let arr = self.i8t.const_array(&kinds.iter().map(|&k| self.i8t.const_int(k as u64, false)).collect::<Vec<_>>());
        let g = self.m.add_global(self.i8t.array_type(kinds.len() as u32), None, "kinds");
        g.set_initializer(&arr);
        g.set_constant(true);
        g.set_linkage(Linkage::Private);
        let p = g.as_pointer_value();
        self.kinds_cache.insert(kinds.to_vec(), p);
        p
    }

    /// Evaluate subscript groups: (kinds, nk, vals).
    fn subs(&mut self, groups: &[Vec<SubItem>]) -> (PointerValue<'ctx>, IntValue<'ctx>, PointerValue<'ctx>) {
        let mut kinds = Vec::new();
        let mut exprs: Vec<&Expr> = Vec::new();
        for g in groups {
            kinds.push(g.len() as u8);
            for it in g {
                match it {
                    SubItem::Expr(e) => {
                        kinds.push(0);
                        exprs.push(e);
                    }
                    SubItem::Range(Some(a), Some(b)) => {
                        kinds.push(1);
                        exprs.push(a);
                        exprs.push(b);
                    }
                    SubItem::Range(Some(a), None) => {
                        kinds.push(2);
                        exprs.push(a);
                    }
                    SubItem::Range(None, Some(b)) => {
                        kinds.push(3);
                        exprs.push(b);
                    }
                    SubItem::Range(None, None) => kinds.push(4),
                }
            }
        }
        let vals = self.alloca_f(exprs.len());
        for (i, e) in exprs.iter().enumerate() {
            let v = self.num(e);
            let p = self.gep(vals, i as u64 * 8);
            self.store_f(p, v);
        }
        let kp = self.kinds_global(&kinds);
        (kp, self.ci(kinds.len() as u64), vals)
    }

    /// Generate a string expression: the result is pushed.
    fn str(&mut self, e: &Expr) {
        match e {
            Expr::Str(s) => {
                let id = self.lit(s);
                self.call("rt_s_lit", &[self.ci(id as u64).into()]);
            }
            Expr::StrVar(v, groups) => {
                let (k, n, vals) = self.subs(groups);
                self.call("rt_s_var", &[self.ci(*v as u64).into(), k.into(), n.into(), vals.into()]);
                self.check();
            }
            Expr::Slice(x, groups) => {
                self.str(x);
                let (k, n, vals) = self.subs(groups);
                self.call("rt_s_slice", &[k.into(), n.into(), vals.into()]);
                self.check();
            }
            Expr::SBin(BinOp::Add, a, b) => {
                self.str(a);
                self.str(b);
                self.call("rt_s_concat", &[]);
            }
            Expr::SAnd(a, b) => {
                self.str(a);
                let y = self.num(b);
                self.call("rt_s_and", &[y.into()]);
            }
            Expr::NumStr(f, x) => {
                let v = self.num(x);
                match f {
                    NumStrFn::Str => {
                        self.call("rt_s_str", &[v.into()]);
                    }
                    NumStrFn::Chr => {
                        self.call("rt_s_chr", &[v.into()]);
                        self.check();
                    }
                }
            }
            Expr::ValStr(x) => {
                self.str(x);
                self.call("rt_s_vals", &[self.vars.into()]);
                self.check();
            }
            Expr::Inkey => {
                self.call("rt_s_inkey", &[]);
            }
            Expr::Screen(y, x) => {
                let a = self.num(y);
                let b = self.num(x);
                self.call("rt_s_screen", &[a.into(), b.into()]);
                self.check();
            }
            Expr::Call(def, s, args) => {
                self.fn_call(*def, *s, args);
            }
            Expr::Param(i, true) => {
                let j = self.fn_sparam_index.get(*i).copied().flatten().unwrap_or(0);
                self.call("rt_s_param", &[self.ci(j as u64).into()]);
            }
            _ => self.fail(E_NONSENSE),
        }
    }

    // ------------------------------------------------ DEF FN

    fn fn_call(&mut self, def: Option<usize>, is_str: bool, args: &[Expr]) -> Option<FloatValue<'ctx>> {
        let Some(d) = def else {
            self.fail(E_FN_WITHOUT_DEF);
            return None;
        };
        let df = &self.prog.defs[d];
        if df.params.len() != args.len() || args.iter().zip(&df.params).any(|(a, p)| a.is_str() != p.1) {
            self.fail(E_PARAM);
            return None;
        }
        if df.body.is_none() {
            self.fail(E_NONSENSE);
            return None;
        }
        let mut nums: Vec<BasicMetadataValueEnum<'ctx>> = vec![self.rt.into(), self.vars.into()];
        for a in args {
            if a.is_str() {
                self.str(a);
            } else {
                let v = self.num(a);
                nums.push(v.into());
            }
        }
        let f = self.fn_decl(d);
        let r = self.b.build_call(f, &nums, "").unwrap().try_as_basic_value();
        self.check();
        if is_str {
            None
        } else {
            match r {
                inkwell::values::ValueKind::Basic(v) => Some(v.into_float_value()),
                _ => None,
            }
        }
    }

    fn fn_decl(&mut self, d: usize) -> FunctionValue<'ctx> {
        if let Some(&f) = self.fn_funcs.get(&d) {
            return f;
        }
        let df = &self.prog.defs[d];
        let mut params: Vec<BasicMetadataTypeEnum<'ctx>> = vec![self.ptrt.into(), self.ptrt.into()];
        for p in &df.params {
            if !p.1 {
                params.push(self.f64t.into());
            }
        }
        let ft = if df.is_str {
            self.c.void_type().fn_type(&params, false)
        } else {
            self.f64t.fn_type(&params, false)
        };
        let f = self.m.add_function(&format!("fn_{d}"), ft, Some(Linkage::Private));
        let noalias = self.c.create_enum_attribute(Attribute::get_named_enum_kind_id("noalias"), 0);
        f.add_attribute(AttributeLoc::Param(1), noalias);
        self.fn_funcs.insert(d, f);
        self.pending_fns.push(d);
        f
    }

    fn gen_fn_body(&mut self, d: usize) {
        let f = self.fn_funcs[&d];
        let df = self.prog.defs[d].clone();
        let save_fn = self.cur_fn;
        let save_rt = self.rt;
        let save_vars = self.vars;
        let save_ret = self.fn_ret;
        let save_np = std::mem::take(&mut self.fn_nparams);
        let save_sp = std::mem::take(&mut self.fn_sparam_index);
        self.cur_fn = f;
        self.rt = f.get_nth_param(0).unwrap().into_pointer_value();
        self.vars = f.get_nth_param(1).unwrap().into_pointer_value();
        let entry = self.c.append_basic_block(f, "entry");
        let body = self.c.append_basic_block(f, "body");
        let ret = self.c.append_basic_block(f, "ret");
        self.ab.position_at_end(entry);
        self.fn_ret = Some(ret);
        let mut ni = 2;
        let mut si = 0u32;
        for p in &df.params {
            if p.1 {
                self.fn_nparams.push(None);
                self.fn_sparam_index.push(Some(si));
                si += 1;
            } else {
                self.fn_nparams.push(Some(f.get_nth_param(ni).unwrap().into_float_value()));
                self.fn_sparam_index.push(None);
                ni += 1;
            }
        }
        self.b.position_at_end(body);
        self.call("rt_fn_enter", &[self.ci(si as u64).into()]);
        self.check();
        let e = df.body.unwrap();
        let v = if df.is_str {
            self.str(&e);
            None
        } else {
            Some(self.num(&e))
        };
        self.call("rt_fn_leave", &[]);
        match v {
            Some(v) => self.b.build_return(Some(&v)).unwrap(),
            None => self.b.build_return(None).unwrap(),
        };
        self.b.position_at_end(ret);
        if df.is_str {
            self.b.build_return(None).unwrap();
        } else {
            self.b.build_return(Some(&self.cf(0.0))).unwrap();
        }
        self.ab.position_at_end(entry);
        self.ab.build_unconditional_branch(body).unwrap();
        self.cur_fn = save_fn;
        self.rt = save_rt;
        self.vars = save_vars;
        self.fn_ret = save_ret;
        self.fn_nparams = save_np;
        self.fn_sparam_index = save_sp;
    }

    // ------------------------------------------------ statements

    fn print_item(&mut self, it: &PrintItem) {
        match it {
            PrintItem::Expr(e) => {
                if e.is_str() {
                    self.str(e);
                    self.call("rt_print_str", &[]);
                } else {
                    let v = self.num(e);
                    self.call("rt_print_num", &[v.into()]);
                }
                self.check();
            }
            PrintItem::Comma => {
                self.call("rt_print_ctrl", &[self.ci(6).into()]);
                self.check();
            }
            PrintItem::Apos => {
                self.call("rt_print_ctrl", &[self.ci(13).into()]);
                self.check();
            }
            PrintItem::Semi => {}
            PrintItem::At(y, x) => {
                let a = self.num(y);
                let b = self.num(x);
                self.call("rt_print_at", &[a.into(), b.into()]);
                self.check();
            }
            PrintItem::Tab(n) => {
                let v = self.num(n);
                self.call("rt_print_tab", &[v.into()]);
                self.check();
            }
            PrintItem::Colour(c, n) => {
                let v = self.num(n);
                self.call("rt_colour_temp", &[self.ci(colour_index(*c)).into(), v.into()]);
                self.check();
            }
            PrintItem::Stream(n) => {
                let v = self.num(n);
                self.call("rt_print_stream", &[v.into()]);
                self.check();
            }
        }
    }

    fn colours(&mut self, cols: &[(Colour, Expr)]) {
        self.call("rt_class09", &[]);
        for (c, e) in cols {
            let v = self.num(e);
            self.call("rt_colour_temp", &[self.ci(colour_index(*c)).into(), v.into()]);
            self.check();
        }
    }

    /// GO TO to a computed line (budget checked).
    fn goto_dynamic(&mut self, x: FloatValue<'ctx>) {
        let id = self.call_i("rt_goto_target", &[x.into()]);
        self.check();
        let past = self.b.build_int_compare(IntPredicate::EQ, id, self.ci(0), "").unwrap();
        let (_, endbb) = self.end_after(self.cur_k);
        let go = self.new_bb("go");
        self.b.build_conditional_branch(past, endbb, go).unwrap();
        self.b.position_at_end(go);
        let p = self.gep(self.rt, HDR_RESUME);
        self.b.build_store(p, id).unwrap();
        let d = self.dispatch.unwrap();
        self.back_edge(d, id);
    }

    fn goto(&mut self, e: &Expr) {
        if let Expr::Num(n) = e {
            let n = *n;
            match crate::rt::find_int2(n) {
                Ok(v) if v < 0xF000 => match self.prog.line_at_or_after(v as u32) {
                    Some(li) => {
                        let k = self.stmt_k[li][0];
                        let bb = self.stmt_bb[li][0];
                        let id = self.ci(self.stmt_id(k) as u64);
                        self.back_edge(bb, id);
                    }
                    None => {
                        let (_, bb) = self.end_after(self.cur_k);
                        self.br(bb);
                        self.dead();
                    }
                },
                _ => self.fail(E_INT_RANGE),
            }
            return;
        }
        let x = self.num(e);
        self.goto_dynamic(x);
    }

    /// Store to an lvalue after the value is known; `prep` already done.
    fn wait_point(&mut self, name: &str, poll: &str, with_vars: bool) {
        // suspend now; resume at a block that polls
        let w = self.new_bb(name);
        let id = self.alloc_id(w);
        self.suspend(self.ci(id as u64), RET_WAITING);
        self.b.position_at_end(w);
        let r = if with_vars {
            self.call_i(poll, &[self.vars.into()])
        } else {
            self.call_i(poll, &[])
        };
        self.check();
        let again = self.new_bb("again");
        let brk = self.new_bb("brk");
        let cont = self.new_bb("cont");
        self.b.build_switch(r, cont, &[(self.ci(1), again), (self.ci(3), brk)]).unwrap();
        self.b.position_at_end(again);
        self.suspend(self.ci(id as u64), RET_WAITING);
        self.b.position_at_end(brk);
        self.fail(E_BREAK);
        self.br(cont);
        self.b.position_at_end(cont);
    }

    fn stmt(&mut self, li: usize, si: usize) {
        let st = self.prog.lines[li].stmts[si].stmt.clone();
        match &st {
            Stmt::Empty | Stmt::DefFn | Stmt::Data => {}
            Stmt::Rem => {
                let (_, bb) = self.line_end(li, si);
                self.br(bb);
                self.dead();
            }
            Stmt::Unsupported(m) => {
                let (line, stmt) = self.positions[self.cur_k as usize];
                self.errors.push(CompileError { line, statement: stmt, message: m.clone() });
            }
            Stmt::Continue => self.unsupported("CONTINUE"),
            Stmt::Let(lv, e) => self.assign(lv, |g| match e.is_str() {
                true => {
                    g.str(e);
                    None
                }
                false => Some(g.num(e)),
            }),
            Stmt::Print(items) => {
                self.call("rt_print_begin", &[]);
                self.check();
                for it in items {
                    self.print_item(it);
                }
                let sep = matches!(items.last(), Some(PrintItem::Comma | PrintItem::Semi | PrintItem::Apos));
                if !sep {
                    self.call("rt_print_ctrl", &[self.ci(13).into()]);
                    self.check();
                }
            }
            Stmt::Input(items) => self.input(items),
            Stmt::Cls => {
                self.call("rt_cls", &[]);
            }
            Stmt::Border(e) => {
                let v = self.num(e);
                self.call("rt_border", &[v.into()]);
                self.check();
            }
            Stmt::Colour(c, e) => {
                let v = self.num(e);
                self.call("rt_colour_stmt", &[self.ci(colour_index(*c)).into(), v.into()]);
                self.check();
            }
            Stmt::Plot(cols, x, y) => {
                self.colours(cols);
                let a = self.num(x);
                let b = self.num(y);
                self.call("rt_plot", &[a.into(), b.into()]);
                self.check();
            }
            Stmt::Draw(cols, x, y, a) => {
                self.colours(cols);
                let xv = self.num(x);
                let yv = self.num(y);
                match a {
                    Some(a) => {
                        let av = self.num(a);
                        self.call("rt_draw_arc", &[xv.into(), yv.into(), av.into()]);
                    }
                    None => {
                        self.call("rt_draw", &[xv.into(), yv.into()]);
                    }
                }
                self.check();
            }
            Stmt::Circle(cols, x, y, r) => {
                self.colours(cols);
                let a = self.num(x);
                let b = self.num(y);
                let c = self.num(r);
                self.call("rt_circle", &[a.into(), b.into(), c.into()]);
                self.check();
            }
            Stmt::If(cond) => {
                let v = self.num(cond);
                let z = self.b.build_float_compare(FloatPredicate::OEQ, v, self.cf(0.0), "").unwrap();
                let (_, endbb) = self.line_end(li, si);
                let t = self.new_bb("then");
                self.b.build_conditional_branch(z, endbb, t).unwrap();
                self.b.position_at_end(t);
            }
            Stmt::For { var, slot, from, to, step, next } => {
                let v = self.num(from);
                let l = self.num(to);
                let s = match step {
                    Some(e) => self.num(e),
                    None => self.cf(1.0),
                };
                let k = self.layout.for_index[*var as usize].unwrap();
                let (next_id, next_bb) = self.next_of(li, si);
                self.store_f(self.var_ptr(*slot as usize), v);
                self.store_f(self.var_ptr(self.layout.limit(k)), l);
                self.store_f(self.var_ptr(self.layout.step(k)), s);
                self.store_f(self.var_ptr(self.layout.label(k)), self.cf(next_id as f64));
                self.for_sites[*var as usize].push((next_bb, next_id));
                let impossible = self.loop_over(v, l, s);
                let skip = self.new_bb("skip");
                self.b.build_conditional_branch(impossible, skip, next_bb).unwrap();
                self.b.position_at_end(skip);
                match next.and_then(|p| self.pos_target(p)) {
                    Some((_, bb)) => self.br(bb),
                    None => {
                        self.fail(E_FOR_WITHOUT_NEXT);
                        self.br(next_bb);
                    }
                }
                self.dead();
            }
            Stmt::Next { var, slot } => self.next(*var, slot.unwrap() as usize, li, si),
            Stmt::GoTo(e) => self.goto(e),
            Stmt::GoSub(e) => {
                let (ret_id, _) = self.next_of(li, si);
                // the GO SUB stack entry is made before the line is checked
                self.call("rt_gosub", &[self.ci(ret_id as u64).into()]);
                self.check();
                self.goto(e);
            }
            Stmt::Return => {
                let id = self.call_i("rt_return", &[]);
                self.check();
                let p = self.gep(self.rt, HDR_RESUME);
                self.b.build_store(p, id).unwrap();
                let d = self.dispatch.unwrap();
                self.back_edge(d, id);
            }
            Stmt::Stop => self.fail(E_STOP),
            Stmt::Run(e) => {
                let x = match e {
                    Some(e) => self.num(e),
                    None => self.cf(0.0),
                };
                // RUN n: GO TO checks n before RESTORE and CLEAR
                self.call("rt_run", &[self.vars.into()]);
                self.check();
                let n = match e {
                    Some(e) => e.clone(),
                    None => Expr::Num(0.0),
                };
                if matches!(n, Expr::Num(_)) {
                    self.goto(&n);
                } else {
                    self.goto_dynamic(x);
                }
            }
            Stmt::Clear(e) => {
                let x = match e {
                    Some(e) => self.num(e),
                    None => self.cf(0.0),
                };
                self.call("rt_clear", &[self.vars.into(), x.into()]);
                self.check();
            }
            Stmt::DimNum(a, dims) | Stmt::DimStr(a, dims) => {
                let vals = self.alloca_f(dims.len());
                for (i, d) in dims.iter().enumerate() {
                    let v = self.num(d);
                    let p = self.gep(vals, i as u64 * 8);
                    self.store_f(p, v);
                }
                let f = if matches!(st, Stmt::DimNum(..)) { "rt_dim_num" } else { "rt_dim_str" };
                self.call(f, &[self.ci(*a as u64).into(), vals.into(), self.ci(dims.len() as u64).into()]);
                self.check();
            }
            Stmt::Read(lvs) => {
                for lv in lvs {
                    let is_str = matches!(lv, LValue::Str(..));
                    self.assign(lv, |g| {
                        if is_str {
                            g.call("rt_read_str", &[g.vars.into()]);
                            g.check();
                            None
                        } else {
                            let v = g.call_f("rt_read_num", &[g.vars.into()]);
                            g.check();
                            Some(v)
                        }
                    });
                }
            }
            Stmt::Restore(e) => {
                let x = match e {
                    Some(e) => self.num(e),
                    None => self.cf(0.0),
                };
                self.call("rt_restore", &[x.into()]);
                self.check();
            }
            Stmt::Randomize(e) => {
                let x = match e {
                    Some(e) => self.num(e),
                    None => self.cf(0.0),
                };
                self.call("rt_randomize", &[x.into()]);
                self.check();
            }
            Stmt::Poke(a, b) | Stmt::Out(a, b) => {
                let x = self.num(a);
                let y = self.num(b);
                let f = if matches!(st, Stmt::Poke(..)) { "rt_poke" } else { "rt_out" };
                self.call(f, &[x.into(), y.into()]);
                self.check();
            }
            Stmt::Beep(d, p) => {
                let x = self.num(d);
                let y = self.num(p);
                self.call("rt_beep", &[x.into(), y.into()]);
                self.check();
                // wait only while more than a frame of sound is queued
                let w = self.new_bb("beepw");
                let id = self.alloc_id(w);
                self.br(w);
                self.b.position_at_end(w);
                let r = self.call_i("rt_beep_wait", &[]);
                let again = self.new_bb("again");
                let brk = self.new_bb("brk");
                let cont = self.new_bb("cont");
                self.b.build_switch(r, cont, &[(self.ci(1), again), (self.ci(3), brk)]).unwrap();
                self.b.position_at_end(again);
                self.suspend(self.ci(id as u64), RET_WAITING);
                self.b.position_at_end(brk);
                self.fail(E_BREAK);
                self.br(cont);
                self.b.position_at_end(cont);
            }
            Stmt::Pause(e) => {
                let x = self.num(e);
                self.call("rt_pause_start", &[x.into()]);
                self.check();
                self.wait_point("pausew", "rt_pause_poll", false);
            }
        }
        // fall through to the next statement
        let (_, bb) = self.next_of(li, si);
        self.br(bb);
    }

    /// FOR/NEXT test: is the loop over (v past l in the direction of s)?
    fn loop_over(&mut self, v: FloatValue<'ctx>, l: FloatValue<'ctx>, s: FloatValue<'ctx>) -> IntValue<'ctx> {
        // NEXT-LOOP: s<0: over if l-v > 0, else if v-l > 0, both with the
        // ROM's subtraction (so loop counts match the ROM's)
        let neg = self.b.build_float_compare(FloatPredicate::OLT, s, self.cf(0.0), "").unwrap();
        let a = self.b.build_select(neg, l, v, "").unwrap().into_float_value();
        let b = self.b.build_select(neg, v, l, "").unwrap().into_float_value();
        self.exact_cmp(BinOp::Gt, a, b, "rt_fp_exact")
    }

    fn next(&mut self, var: u8, slot: usize, li: usize, si: usize) {
        let vp = self.var_ptr(slot);
        let Some(k) = self.layout.for_index[var as usize] else {
            // never a FOR variable
            let v = self.load_f(vp);
            self.undef_check(v);
            self.fail(E_NEXT_WITHOUT_FOR);
            return;
        };
        let label = self.load_f(self.var_ptr(self.layout.label(k)));
        let none = self.b.build_float_compare(FloatPredicate::OEQ, label, self.cf(0.0), "").unwrap();
        let nofor = self.new_bb("nofor");
        let ok = self.new_bb("isfor");
        self.b.build_conditional_branch(none, nofor, ok).unwrap();
        self.b.position_at_end(nofor);
        let v = self.load_f(vp);
        self.undef_check(v);
        self.fail(E_NEXT_WITHOUT_FOR);
        self.br(ok);
        self.b.position_at_end(ok);
        let v = self.load_f(vp);
        let s = self.load_f(self.var_ptr(self.layout.step(k)));
        // The ROM's addition unless both are integers (where f64 gives the
        // same result): loop counts with fractional steps match the ROM.
        let nv = self.exact_bin(BinOp::Add, v, s, "rt_fp_exact");
        self.store_f(vp, nv);
        let l = self.load_f(self.var_ptr(self.layout.limit(k)));
        let over = self.loop_over(nv, l, s);
        let (_, next_bb) = self.next_of(li, si);
        let back = self.new_bb("loop");
        self.b.build_conditional_branch(over, next_bb, back).unwrap();
        self.b.position_at_end(back);
        // jump to the stored looping statement: fast path for the known
        // FOR sites of this variable
        let sites = self.for_sites_for(var, li, si);
        for (bb, id) in sites {
            let is = self.b.build_float_compare(FloatPredicate::OEQ, label, self.cf(id as f64), "").unwrap();
            let yes = self.new_bb("site");
            let no = self.new_bb("notsite");
            self.b.build_conditional_branch(is, yes, no).unwrap();
            self.b.position_at_end(yes);
            self.back_edge(bb, self.ci(id as u64));
            self.b.position_at_end(no);
        }
        let id = self.b.build_float_to_unsigned_int(label, self.i32t, "").unwrap();
        let p = self.gep(self.rt, HDR_RESUME);
        self.b.build_store(p, id).unwrap();
        let d = self.dispatch.unwrap();
        self.back_edge(d, id);
    }

    /// The FOR of this letter the NEXT at (nl, ns) most likely belongs to
    /// (the nearest one before it, else the first after): its looping
    /// statement gets a direct jump, other cases go through the dispatch.
    fn for_sites_for(&mut self, var: u8, nl: usize, ns: usize) -> Vec<(BasicBlock<'ctx>, u32)> {
        let mut before = None;
        let mut after = None;
        for li in 0..self.prog.lines.len() {
            for si in 0..self.prog.lines[li].stmts.len() {
                if let Stmt::For { var: fv, .. } = self.prog.lines[li].stmts[si].stmt {
                    if fv == var {
                        if (li, si) < (nl, ns) {
                            before = Some((li, si));
                        } else if after.is_none() {
                            after = Some((li, si));
                        }
                    }
                }
            }
        }
        match before.or(after) {
            Some((li, si)) => {
                let (id, bb) = self.next_of(li, si);
                vec![(bb, id)]
            }
            None => Vec::new(),
        }
    }

    /// LET-style assignment: the destination first (subscripts), then
    /// `value` (returns a number, or pushes a string).
    fn assign(&mut self, lv: &LValue, value: impl FnOnce(&mut Self) -> Option<FloatValue<'ctx>>) {
        match lv {
            LValue::Num(slot) => {
                let v = value(self).unwrap();
                self.store_f(self.var_ptr(*slot as usize), v);
            }
            LValue::NumArr(a, subs) => {
                let p = self.arr_elem(*a, subs);
                let v = value(self).unwrap();
                self.store_f(p, v);
            }
            LValue::Str(v, groups) => {
                let (k, n, vals) = self.subs(groups);
                value(self);
                self.call("rt_s_assign", &[self.ci(*v as u64).into(), k.into(), n.into(), vals.into()]);
                self.check();
            }
        }
    }

    fn input(&mut self, items: &[InputItem]) {
        self.call("rt_input_begin", &[]);
        self.check();
        for it in items {
            match it {
                InputItem::Print(p) => self.print_item(p),
                InputItem::Var(lv) | InputItem::Line(lv) => {
                    let line = matches!(it, InputItem::Line(_));
                    let kind = match lv {
                        LValue::Str(..) => {
                            if line {
                                2
                            } else {
                                1
                            }
                        }
                        _ => 0,
                    };
                    match lv {
                        LValue::Num(slot) => {
                            self.call("rt_input_target_num", &[self.ci(*slot as u64).into()]);
                        }
                        LValue::NumArr(a, subs) => {
                            let vals = self.alloca_f(subs.len());
                            for (i, s) in subs.iter().enumerate() {
                                let v = self.num(s);
                                let p = self.gep(vals, i as u64 * 8);
                                self.store_f(p, v);
                            }
                            self.call(
                                "rt_input_target_arr",
                                &[self.ci(*a as u64).into(), vals.into(), self.ci(subs.len() as u64).into()],
                            );
                            self.check();
                        }
                        LValue::Str(v, groups) => {
                            let (k, n, vals) = self.subs(groups);
                            self.call("rt_input_target_str", &[self.ci(*v as u64).into(), k.into(), n.into(), vals.into()]);
                        }
                    }
                    self.call("rt_input_start", &[self.ci(kind).into()]);
                    self.check();
                    self.wait_point("inputw", "rt_input_poll", true);
                }
            }
        }
        self.call("rt_input_end", &[]);
    }
}

fn llvm_type<'ctx>(g: &Gen<'_, 'ctx>, c: char) -> Option<BasicMetadataTypeEnum<'ctx>> {
    match c {
        'p' => Some(g.ptrt.into()),
        'f' => Some(g.f64t.into()),
        'i' => Some(g.i32t.into()),
        _ => None,
    }
}

/// Compile a parsed program to native code.
pub fn compile(prog: &Program, exact: bool) -> Result<(Jit, CompiledInfo), CompileError> {
    let ctx: &'static Context = Box::leak(Box::new(Context::create()));
    let ctx_ptr = ctx as *const Context as *mut Context;
    let free_ctx = || unsafe { drop(Box::from_raw(ctx_ptr)) };
    Target::initialize_native(&InitializationConfig::default())
        .map_err(|e| CompileError { line: 0, statement: 0, message: format!("LLVM: {e}") })?;
    let module = ctx.create_module("basic");
    let b = ctx.create_builder();
    let ab = ctx.create_builder();
    let f64t = ctx.f64_type();
    let i32t = ctx.i32_type();
    let ptrt = ctx.ptr_type(AddressSpace::default());
    let main_t = i32t.fn_type(&[ptrt.into(), ptrt.into()], false);
    let main = module.add_function("basic_main", main_t, None);
    let noalias = ctx.create_enum_attribute(Attribute::get_named_enum_kind_id("noalias"), 0);
    main.add_attribute(AttributeLoc::Param(1), noalias);
    let layout = Layout::new(&prog.syms);
    // (Not `dereferenceable`: it lets LICM promote loop variables into phi
    // webs through the dispatch, measured slower than L1 loads/stores.)
    let mut g = Gen {
        c: ctx,
        m: &module,
        b,
        ab,
        prog,
        exact,
        f64t,
        i32t,
        i64t: ctx.i64_type(),
        i8t: ctx.i8_type(),
        ptrt,
        rtf: RtFns { map: HashMap::new() },
        cur_fn: main,
        rt: main.get_nth_param(0).unwrap().into_pointer_value(),
        vars: main.get_nth_param(1).unwrap().into_pointer_value(),
        stmt_bb: Vec::new(),
        stmt_k: Vec::new(),
        positions: Vec::new(),
        resume: Vec::new(),
        next_id: 1,
        end_bb: HashMap::new(),
        err_bb: HashMap::new(),
        cur_k: 0,
        dispatch: None,
        fn_ret: None,
        fn_nparams: Vec::new(),
        fn_sparam_index: Vec::new(),
        fn_funcs: HashMap::new(),
        pending_fns: Vec::new(),
        lits: Vec::new(),
        lit_index: HashMap::new(),
        layout: layout.clone(),
        errors: Vec::new(),
        kinds_cache: HashMap::new(),
        for_sites: vec![Vec::new(); 26],
    };
    // runtime declarations
    let mut addrs = Vec::new();
    for (name, args, ret, addr) in rt_decls() {
        let params: Vec<BasicMetadataTypeEnum> = args.iter().map(|&c| llvm_type(&g, c).unwrap()).collect();
        let ft = match ret {
            'f' => f64t.fn_type(&params, false),
            'i' => i32t.fn_type(&params, false),
            _ => ctx.void_type().fn_type(&params, false),
        };
        let f = module.add_function(name, ft, Some(Linkage::External));
        g.rtf.map.insert(name, f);
        addrs.push((name, addr));
    }
    // blocks and ids
    let entry = ctx.append_basic_block(main, "entry");
    let dispatch = ctx.append_basic_block(main, "dispatch");
    g.dispatch = Some(dispatch);
    g.ab.position_at_end(entry);
    let mut k = 0u32;
    for (li, line) in prog.lines.iter().enumerate() {
        let mut bbs = Vec::new();
        let mut ks = Vec::new();
        for st in &line.stmts {
            let bb = ctx.append_basic_block(main, &format!("l{}s{}", line.number, st.number));
            bbs.push(bb);
            ks.push(k);
            g.positions.push((line.number, st.number));
            k += 1;
        }
        let _ = li;
        g.stmt_bb.push(bbs);
        g.stmt_k.push(ks);
    }
    g.next_id = k + 1;
    for li in 0..prog.lines.len() {
        for si in 0..prog.lines[li].stmts.len() {
            let kk = g.stmt_k[li][si];
            let id = g.stmt_id(kk);
            g.resume.push((id, g.stmt_bb[li][si]));
        }
    }
    if g.positions.is_empty() {
        g.positions.push((0, 1));
    }
    // statements
    for li in 0..prog.lines.len() {
        for si in 0..prog.lines[li].stmts.len() {
            g.cur_k = g.stmt_k[li][si];
            g.b.position_at_end(g.stmt_bb[li][si]);
            g.stmt(li, si);
        }
    }
    // DEF FN functions (may add more as they call each other)
    while let Some(d) = g.pending_fns.pop() {
        g.gen_fn_body(d);
    }
    // the start (id 0) and the dispatch
    let start = if prog.lines.is_empty() {
        g.cur_k = 0;
        g.end_after(0).1
    } else {
        g.stmt_bb[0][0]
    };
    g.b.position_at_end(dispatch);
    let r = g.load_i(g.gep(g.rt, HDR_RESUME));
    let cases: Vec<(IntValue, BasicBlock)> = g.resume.iter().map(|&(id, bb)| (g.ci(id as u64), bb)).collect();
    g.b.build_switch(r, start, &cases).unwrap();
    g.ab.position_at_end(entry);
    g.ab.build_unconditional_branch(dispatch).unwrap();
    // leftover continuation blocks after jumps are unreachable
    let mut funcs = vec![main];
    funcs.extend(g.fn_funcs.values().copied());
    for f in funcs {
        for bb in f.get_basic_block_iter() {
            if bb.get_terminator().is_none() {
                g.b.position_at_end(bb);
                g.b.build_unreachable().unwrap();
            }
        }
    }

    if !g.errors.is_empty() {
        let e = g.errors.remove(0);
        drop(g);
        drop(module);
        free_ctx();
        return Err(e);
    }
    if let Err(e) = module.verify() {
        drop(g);
        drop(module);
        free_ctx();
        return Err(CompileError { line: 0, statement: 0, message: format!("internal: LLVM verify: {e}") });
    }
    // optimise
    let triple = TargetMachine::get_default_triple();
    let target = Target::from_triple(&triple).map_err(|e| CompileError { line: 0, statement: 0, message: e.to_string() })?;
    let tm = target
        .create_target_machine(
            &triple,
            &TargetMachine::get_host_cpu_name().to_string(),
            &TargetMachine::get_host_cpu_features().to_string(),
            OptimizationLevel::Aggressive,
            RelocMode::Default,
            CodeModel::JITDefault,
        )
        .ok_or_else(|| CompileError { line: 0, statement: 0, message: "no LLVM target machine".into() })?;
    module.set_triple(&triple);
    module.set_data_layout(&tm.get_target_data().get_data_layout());
    let opts = PassBuilderOptions::create();
    let passes = std::env::var("ZX_BASIC_PASSES").unwrap_or_else(|_| "default<O2>".to_string());
    let t0 = std::time::Instant::now();
    module
        .run_passes(&passes, &tm, opts)
        .map_err(|e| CompileError { line: 0, statement: 0, message: format!("LLVM passes: {e}") })?;
    let size: usize = module
        .get_functions()
        .map(|f| f.get_basic_block_iter().map(|b| b.get_instructions().count()).sum::<usize>())
        .sum();
    if std::env::var_os("ZX_BASIC_TIME").is_some() {
        eprintln!("passes {passes}: {:?}, {size} instructions", t0.elapsed());
    }
    if std::env::var_os("ZX_BASIC_DUMP_IR").is_some() {
        eprintln!("{}", module.print_to_string().to_string());
    }
    let info = CompiledInfo {
        positions: g.positions.clone(),
        line_first_id: (0..prog.lines.len()).map(|li| g.stmt_id(g.stmt_k[li][0])).collect(),
        lits: g.lits.clone(),
        layout,
    };
    drop(g);
    let t1 = std::time::Instant::now();
    // The backend's greedy register allocator is slow on very large
    // functions; long programs get the fast one (about half the speed in
    // tight loops, still far beyond the ROM).
    let cg = match std::env::var("ZX_BASIC_CG").as_deref() {
        Ok("0") => OptimizationLevel::None,
        Ok("1") => OptimizationLevel::Less,
        Ok("2") => OptimizationLevel::Default,
        Ok("3") => OptimizationLevel::Aggressive,
        _ if size > 15_000 => OptimizationLevel::None,
        _ => OptimizationLevel::Aggressive,
    };
    let engine = module
        .create_jit_execution_engine(cg)
        .map_err(|e| CompileError { line: 0, statement: 0, message: format!("LLVM JIT: {e}") })?;
    // (declarations the optimiser found unused are gone)
    for (name, addr) in addrs {
        if let Some(f) = module.get_function(name) {
            engine.add_global_mapping(&f, addr);
        }
    }
    let addr = engine
        .get_function_address("basic_main")
        .map_err(|e| CompileError { line: 0, statement: 0, message: format!("LLVM JIT: {e:?}") })?;
    let entry: EntryFn = unsafe { std::mem::transmute::<usize, EntryFn>(addr) };
    if std::env::var_os("ZX_BASIC_TIME").is_some() {
        eprintln!("jit codegen: {:?}", t1.elapsed());
    }
    Ok((Jit { engine: Some(engine), module: Some(module), context: ctx_ptr, entry }, info))
}

#[allow(dead_code)]
fn _types(t: BasicTypeEnum) -> BasicTypeEnum {
    t
}
