//! Z80 to LLVM IR.
//!
//! A *region* (several basic blocks of Z80 code) becomes one LLVM function
//! `void region(Z80* noalias, Ctx* noalias)`, working directly on the
//! caller's CPU struct. The hot registers are loaded into allocas on
//! entry and stored back on every exit; LLVM's SROA turns them into SSA
//! values, so flags that are computed and then overwritten disappear.
//!
//! Inside the function, control goes from block to block directly
//! (`br`), through a *landing* in front of each block that checks that the
//! whole block fits before `until` (so the instructions run are exactly
//! those the interpreter would run) and, when coming from another 16 KB slot
//! or through a dynamic jump, that the slot still holds the memory the
//! block was compiled from. Dynamic jumps (RET, JP (HL)) go through a
//! `switch` over the region's block addresses. Anything else leaves the
//! function with `Z80::pc` set: the dispatcher in `lib.rs` continues.
//!
//! The instruction semantics mirror `z80::exec` (the reference): every
//! memory, I/O and internal cycle adds the same T-states in the same order,
//! I/O calls get the same `t`, and F/Q/WZ/R are computed bit for bit.

use std::collections::HashMap;

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::{FunctionType, IntType, PointerType};
use inkwell::values::{FunctionValue, IntValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use crate::decode::{Flow, Info};
use crate::state::{Ctx, jit_in, jit_out};
use z80::Z80;

const C: u8 = 0x01;
const N: u8 = 0x02;
const P: u8 = 0x04;
const X: u8 = 0x08;
const H: u8 = 0x10;
const Y: u8 = 0x20;
const Z: u8 = 0x40;
const S: u8 = 0x80;

/// One instruction of a planned block.
#[derive(Clone, Debug)]
pub(crate) struct InstPlan {
    pub pc: u16,
    pub info: Info,
}

/// A straight-line block of instructions, all in one 16 KB slot.
#[derive(Clone, Debug)]
pub(crate) struct BlockPlan {
    pub start: u16,
    pub slot: usize,
    pub id: u32,
    pub insts: Vec<InstPlan>,
    /// The bytes from `start` to the end of the last instruction.
    pub bytes: Vec<u8>,
    /// Per byte: an operand that is read from memory at run time (it has
    /// been modified while compiled) instead of being compiled in.
    pub volatile: Vec<bool>,
}

impl BlockPlan {
    pub fn end(&self) -> u16 {
        self.start.wrapping_add(self.bytes.len() as u16)
    }
}

/// Index register selected by a DD/FD prefix.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Idx {
    Hl,
    Ix,
    Iy,
}

/// The allocas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
enum R {
    A,
    F,
    B,
    Cr,
    D,
    E,
    Hr,
    L,
    Af_,
    Bc_,
    De_,
    Hl_,
    Ix,
    Iy,
    Sp,
    Wz,
    I,
    /// Ctx::rr, the free-running R counter.
    Rr,
    /// Z80::r, whose bit 7 is R's bit 7.
    R7,
    Q,
    Iff1,
    Iff2,
    Im,
    Ei,
    LdAir,
    Halted,
    T,
}
const NREGS: usize = R::T as usize + 1;
const ALL_REGS: [R; NREGS] = [
    R::A,
    R::F,
    R::B,
    R::Cr,
    R::D,
    R::E,
    R::Hr,
    R::L,
    R::Af_,
    R::Bc_,
    R::De_,
    R::Hl_,
    R::Ix,
    R::Iy,
    R::Sp,
    R::Wz,
    R::I,
    R::Rr,
    R::R7,
    R::Q,
    R::Iff1,
    R::Iff2,
    R::Im,
    R::Ei,
    R::LdAir,
    R::Halted,
    R::T,
];

/// Where a register lives: (in Ctx rather than in the Z80, byte offset,
/// width in bits). The 8-bit registers are the bytes of the little-endian
/// register pairs of `z80::Z80` (high byte at +1).
fn reg_field(r: R) -> (bool, usize, u32) {
    use core::mem::offset_of;
    let cpu = |off: usize, bits: u32| (false, off, bits);
    match r {
        R::A => cpu(offset_of!(Z80, af) + 1, 8),
        R::F => cpu(offset_of!(Z80, af), 8),
        R::B => cpu(offset_of!(Z80, bc) + 1, 8),
        R::Cr => cpu(offset_of!(Z80, bc), 8),
        R::D => cpu(offset_of!(Z80, de) + 1, 8),
        R::E => cpu(offset_of!(Z80, de), 8),
        R::Hr => cpu(offset_of!(Z80, hl) + 1, 8),
        R::L => cpu(offset_of!(Z80, hl), 8),
        R::Af_ => cpu(offset_of!(Z80, af_alt), 16),
        R::Bc_ => cpu(offset_of!(Z80, bc_alt), 16),
        R::De_ => cpu(offset_of!(Z80, de_alt), 16),
        R::Hl_ => cpu(offset_of!(Z80, hl_alt), 16),
        R::Ix => cpu(offset_of!(Z80, ix), 16),
        R::Iy => cpu(offset_of!(Z80, iy), 16),
        R::Sp => cpu(offset_of!(Z80, sp), 16),
        R::Wz => cpu(offset_of!(Z80, wz), 16),
        R::I => cpu(offset_of!(Z80, i), 8),
        R::Rr => (true, offset_of!(Ctx, rr), 8),
        R::R7 => cpu(offset_of!(Z80, r), 8),
        R::Q => cpu(offset_of!(Z80, q), 8),
        // bool fields: 1 byte, 0 or 1.
        R::Iff1 => cpu(offset_of!(Z80, iff1), 8),
        R::Iff2 => cpu(offset_of!(Z80, iff2), 8),
        R::Im => cpu(offset_of!(Z80, im), 8),
        R::Ei => cpu(offset_of!(Z80, ei_pending), 8),
        R::LdAir => cpu(offset_of!(Z80, ld_a_ir), 8),
        R::Halted => cpu(offset_of!(Z80, halted), 8),
        R::T => (true, offset_of!(Ctx, t), 64),
    }
}

const _: () = assert!(core::mem::size_of::<bool>() == 1);

/// Registers kept in SSA values (allocas) inside a function; the others are
/// read and written in the Z80 directly (they are rarely used, and keeping
/// them out of the phis at every join makes code generation much cheaper).
fn in_ssa(r: R) -> bool {
    matches!(r, R::A | R::F | R::B | R::Cr | R::D | R::E | R::Hr | R::L | R::Ix | R::Iy | R::Sp | R::T)
}

/// Where control goes after an instruction.
#[derive(Clone, Copy)]
enum Target<'ctx> {
    Static(u16),
    Dyn(IntValue<'ctx>),
}

/// Compiles regions into one module.
pub(crate) struct ModuleBuilder<'ctx> {
    pub cx: &'ctx Context,
    pub module: Module<'ctx>,
    b: Builder<'ctx>,
}

/// Per-block results.
pub(crate) struct BlockOut {
    /// T-states of all instructions but the last: the block runs entirely
    /// iff `t + prefix_t < until`.
    pub prefix_t: u32,
}

impl<'ctx> ModuleBuilder<'ctx> {
    pub fn new(cx: &'ctx Context, name: &str) -> Self {
        ModuleBuilder { cx, module: cx.create_module(name), b: cx.create_builder() }
    }

    pub fn into_module(self) -> Module<'ctx> {
        self.module
    }

    /// Emit the function `name` for the region `blocks` (the first block is
    /// the root). `is_stop` tells which addresses are stop points (repeat
    /// instructions there must not loop internally).
    pub fn region(&self, name: &str, blocks: &[BlockPlan], is_stop: &dyn Fn(u16) -> bool) -> Vec<BlockOut> {
        let cx = self.cx;
        let ptr = cx.ptr_type(AddressSpace::default());
        let fty = cx.void_type().fn_type(&[ptr.into(), ptr.into()], false);
        let f = self.module.add_function(name, fty, Some(Linkage::External));
        for k in 0..2 {
            let noalias = cx.create_enum_attribute(Attribute::get_named_enum_kind_id("noalias"), 0);
            f.add_attribute(AttributeLoc::Param(k), noalias);
        }
        let nounwind = cx.create_enum_attribute(Attribute::get_named_enum_kind_id("nounwind"), 0);
        f.add_attribute(AttributeLoc::Function, nounwind);
        let cpu = f.get_nth_param(0).unwrap().into_pointer_value();
        let ctxp = f.get_nth_param(1).unwrap().into_pointer_value();
        let entry = cx.append_basic_block(f, "entry");
        self.b.position_at_end(entry);

        let mut tr = Tr::new(cx, &self.module, &self.b, f, cpu, ctxp, ptr);
        tr.prologue();
        // Bodies.
        let mut outs = Vec::with_capacity(blocks.len());
        for (bi, blk) in blocks.iter().enumerate() {
            let body = tr.body_bb(blk.start);
            tr.b.position_at_end(body);
            tr.blk = bi;
            outs.push(tr.block(blk, is_stop));
        }
        // The dispatcher for dynamic targets (also the function entry).
        tr.b.position_at_end(tr.dispatch);
        let pc = tr.b.build_load(tr.t16, tr.dpc, "dpc").unwrap().into_int_value();
        let cases: Vec<(IntValue<'ctx>, BasicBlock<'ctx>)> =
            blocks.iter().map(|b| (tr.c16(b.start), tr.landing(b.start, true))).collect();
        let defb = cx.append_basic_block(f, "nodyn");
        tr.b.build_switch(pc, defb, &cases).unwrap();
        tr.b.position_at_end(defb);
        tr.b.build_store(tr.epc, pc).unwrap();
        tr.b.build_unconditional_branch(tr.exit).unwrap();
        // Landings: guards in front of the blocks.
        let starts: HashMap<u16, usize> = blocks.iter().enumerate().map(|(i, b)| (b.start, i)).collect();
        let landings: Vec<((u16, bool), BasicBlock<'ctx>)> = tr.landings.iter().map(|(k, v)| (*k, *v)).collect();
        for ((pc, check_id), bb) in landings {
            tr.b.position_at_end(bb);
            // A stop point (only ever the root) is never entered from inside:
            // the dispatcher must see it.
            match starts.get(&pc).filter(|_| !is_stop(pc)) {
                Some(&bi) => {
                    let blk = &blocks[bi];
                    let t = tr.ld(R::T);
                    let lim = tr.add64(t, outs[bi].prefix_t as u64);
                    let mut ok = tr.b.build_int_compare(IntPredicate::ULT, lim, tr.until, "fits").unwrap();
                    if check_id {
                        let same =
                            tr.b.build_int_compare(IntPredicate::EQ, tr.ids[blk.slot], tr.c32(blk.id), "same").unwrap();
                        ok = tr.b.build_and(ok, same, "ok").unwrap();
                    }
                    let body = tr.body_bb(pc);
                    let ex = tr.exit_bb_for(pc);
                    tr.br_likely(ok, body, ex);
                }
                None => {
                    let ex = tr.exit_bb_for(pc);
                    tr.b.build_unconditional_branch(ex).unwrap();
                }
            }
        }
        // The common exit: registers back to the Z80.
        tr.b.position_at_end(tr.exit);
        tr.epilogue();
        outs
    }
}

struct Tr<'ctx, 'm> {
    cx: &'ctx Context,
    b: &'m Builder<'ctx>,
    f: FunctionValue<'ctx>,
    /// The `Z80` and the `Ctx`.
    cpu: PointerValue<'ctx>,
    ctxp: PointerValue<'ctx>,
    ptr: PointerType<'ctx>,
    t8: IntType<'ctx>,
    t16: IntType<'ctx>,
    t32: IntType<'ctx>,
    t64: IntType<'ctx>,
    regs: Vec<Option<PointerValue<'ctx>>>,
    /// Set (non-zero) by a store into code or a memory map change: leave
    /// after the current instruction.
    flag: PointerValue<'ctx>,
    /// Exit PC.
    epc: PointerValue<'ctx>,
    exit: BasicBlock<'ctx>,
    /// Dynamic jump target.
    dpc: PointerValue<'ctx>,
    dispatch: BasicBlock<'ctx>,
    until: IntValue<'ctx>,
    ids: [IntValue<'ctx>; 4],
    io: PointerValue<'ctx>,
    landings: HashMap<(u16, bool), BasicBlock<'ctx>>,
    bodies: HashMap<u16, BasicBlock<'ctx>>,
    exits: HashMap<u16, BasicBlock<'ctx>>,
    in_ty: FunctionType<'ctx>,
    out_ty: FunctionType<'ctx>,
    ctpop8: FunctionValue<'ctx>,

    // Per block / instruction.
    blk: usize,
    slot: usize,
    start: u16,
    bytes: Vec<u8>,
    volatile: Vec<bool>,
    /// Address of the next byte to decode.
    pc: u16,
    /// T-states added unconditionally by the current instruction.
    inst_t: u32,
    /// The current instruction may set `flag`.
    may_stop: bool,
    /// Stores emitted so far by the current instruction (iteration).
    nstores: u32,
    /// EI / LD A,I latch known to be 0 already (no store needed).
    ei_zero: bool,
    ldair_zero: bool,
    /// The builder is positioned after a terminator (no live block).
    dead: bool,
}

impl<'ctx, 'm> Tr<'ctx, 'm> {
    fn new(
        cx: &'ctx Context,
        module: &'m Module<'ctx>,
        b: &'m Builder<'ctx>,
        f: FunctionValue<'ctx>,
        cpu: PointerValue<'ctx>,
        ctxp: PointerValue<'ctx>,
        ptr: PointerType<'ctx>,
    ) -> Self {
        let t8 = cx.i8_type();
        let t16 = cx.i16_type();
        let t32 = cx.i32_type();
        let t64 = cx.i64_type();
        let in_ty = t32.fn_type(&[ptr.into(), t32.into(), t64.into()], false);
        let out_ty = t32.fn_type(&[ptr.into(), t32.into(), t32.into(), t64.into()], false);
        let ctpop = inkwell::intrinsics::Intrinsic::find("llvm.ctpop").unwrap();
        let ctpop8 = ctpop.get_declaration(module, &[t8.into()]).unwrap();
        let exit = cx.append_basic_block(f, "exit");
        let dispatch = cx.append_basic_block(f, "dispatch");
        Tr {
            cx,
            b,
            f,
            cpu,
            ctxp,
            ptr,
            t8,
            t16,
            t32,
            t64,
            regs: Vec::new(),
            flag: cpu,
            epc: cpu,
            exit,
            dpc: cpu,
            dispatch,
            until: t64.const_zero(),
            ids: [t32.const_zero(); 4],
            io: cpu,
            landings: HashMap::new(),
            bodies: HashMap::new(),
            exits: HashMap::new(),
            in_ty,
            out_ty,
            ctpop8,
            blk: 0,
            slot: 0,
            start: 0,
            bytes: Vec::new(),
            volatile: Vec::new(),
            pc: 0,
            inst_t: 0,
            may_stop: false,
            nstores: 0,
            ei_zero: false,
            ldair_zero: false,
            dead: false,
        }
    }

    // ------------------------------------------------------------ plumbing

    /// A field of the Z80 (`offset_of!(Z80, ..)`).
    fn cfield(&self, off: usize) -> PointerValue<'ctx> {
        // SAFETY (IR): offsets come from offset_of!.
        unsafe { self.b.build_gep(self.t8, self.cpu, &[self.t64.const_int(off as u64, false)], "cf").unwrap() }
    }

    /// A field of the Ctx (`offset_of!(Ctx, ..)`).
    fn field(&self, off: usize) -> PointerValue<'ctx> {
        // SAFETY (IR): offsets come from offset_of!.
        unsafe { self.b.build_gep(self.t8, self.ctxp, &[self.t64.const_int(off as u64, false)], "xf").unwrap() }
    }

    fn reg_home(&self, r: R) -> PointerValue<'ctx> {
        let (in_ctx, off, _) = reg_field(r);
        if in_ctx { self.field(off) } else { self.cfield(off) }
    }

    fn int_ty(&self, bits: u32) -> IntType<'ctx> {
        match bits {
            8 => self.t8,
            16 => self.t16,
            32 => self.t32,
            _ => self.t64,
        }
    }

    fn prologue(&mut self) {
        let b = self.b;
        for r in ALL_REGS {
            let (_, _, bits) = reg_field(r);
            if !in_ssa(r) {
                self.regs.push(None);
                continue;
            }
            let ty = self.int_ty(bits);
            let a = b.build_alloca(ty, &format!("{r:?}")).unwrap();
            let v = b.build_load(ty, self.reg_home(r), "").unwrap().into_int_value();
            b.build_store(a, v).unwrap();
            self.regs.push(Some(a));
        }
        // The R counter starts from Z80::r.
        let r = b.build_load(self.t8, self.reg_home(R::R7), "r").unwrap();
        b.build_store(self.reg_home(R::Rr), r).unwrap();
        self.flag = b.build_alloca(self.t8, "flag").unwrap();
        b.build_store(self.flag, self.c8(0)).unwrap();
        self.epc = b.build_alloca(self.t16, "epc").unwrap();
        self.dpc = b.build_alloca(self.t16, "dpc").unwrap();
        let pc = b.build_load(self.t16, self.cfield(core::mem::offset_of!(Z80, pc)), "pc0").unwrap();
        b.build_store(self.dpc, pc).unwrap();
        b.build_store(self.epc, pc).unwrap();
        self.until =
            b.build_load(self.t64, self.field(core::mem::offset_of!(Ctx, until)), "until").unwrap().into_int_value();
        for s in 0..4 {
            self.ids[s] = b
                .build_load(self.t32, self.field(core::mem::offset_of!(Ctx, ids) + 4 * s), "id")
                .unwrap()
                .into_int_value();
        }
        self.io = b.build_load(self.ptr, self.field(core::mem::offset_of!(Ctx, io)), "io").unwrap().into_pointer_value();
        b.build_unconditional_branch(self.dispatch).unwrap();
    }

    fn epilogue(&mut self) {
        let b = self.b;
        for r in ALL_REGS.into_iter().filter(|&r| in_ssa(r)) {
            let v = self.ld(r);
            b.build_store(self.reg_home(r), v).unwrap();
        }
        // R: bit 7 from Z80::r, bits 0-6 from the counter.
        let r7 = self.and(self.ld(R::R7), self.c8(0x80));
        let rr = self.and(self.ld(R::Rr), self.c8(0x7F));
        b.build_store(self.reg_home(R::R7), self.or(r7, rr)).unwrap();
        let pc = b.build_load(self.t16, self.epc, "").unwrap().into_int_value();
        b.build_store(self.cfield(core::mem::offset_of!(Z80, pc)), pc).unwrap();
        self.chain(pc);
    }

    /// Instead of returning to the dispatcher, jump straight into the
    /// region of the block at `pc` when nothing needs the dispatcher: no
    /// store into code or map change to handle, not HALT/EI, before `until`,
    /// and the target's handle carries the current stamp (the dispatcher
    /// checked that region under this memory map and verification epoch,
    /// and the block is not a stop point), and the block fits before
    /// `until`, so its landing lets it run: every chained call makes
    /// progress. `musttail`: chains of regions do not grow the stack.
    fn chain(&mut self, pc: IntValue<'ctx>) {
        let b = self.b;
        let ret = self.new_bb("ret");
        let look = self.new_bb("chain");
        let chk = self.new_bb("stamp");
        let go = self.new_bb("jump");
        let smc = b.build_load(self.t32, self.field(core::mem::offset_of!(Ctx, smc_n)), "").unwrap().into_int_value();
        let halt = b.build_load(self.t8, self.cfield(core::mem::offset_of!(Z80, halted)), "").unwrap().into_int_value();
        let ei = b.build_load(self.t8, self.cfield(core::mem::offset_of!(Z80, ei_pending)), "").unwrap().into_int_value();
        let t = self.ld(R::T);
        let late = b.build_int_compare(IntPredicate::UGE, t, self.until, "").unwrap();
        let busy = self.or(self.zx(self.ne(smc, self.c32(0)), self.t8), self.or(halt, ei));
        let stop = b.build_or(self.nz8(busy), late, "").unwrap();
        self.br_unlikely(stop, ret, look);
        b.position_at_end(look);
        let slot = self.zx(self.shr(pc, 14), self.t64);
        let tables = self.field(core::mem::offset_of!(Ctx, entries));
        // SAFETY (IR): slot < 4; the entry index < 16384.
        let tp = unsafe { b.build_gep(self.ptr, tables, &[slot], "").unwrap() };
        let table = b.build_load(self.ptr, tp, "").unwrap().into_pointer_value();
        let idx = self.zx(self.and(pc, self.c16(0x3FFF)), self.t64);
        let off = b
            .build_int_add(
                b.build_int_mul(idx, self.t64.const_int(crate::ENTRY_SIZE as u64, false), "").unwrap(),
                self.t64.const_int(crate::ENTRY_HANDLE as u64, false),
                "",
            )
            .unwrap();
        let hpp = unsafe { b.build_gep(self.t8, table, &[off], "").unwrap() };
        let h = b.build_load(self.ptr, hpp, "h").unwrap().into_pointer_value();
        let none = b.build_is_null(h, "").unwrap();
        // The target block must fit before `until` (or its landing would
        // leave again at once, and we would come straight back here).
        let poff = b
            .build_int_add(
                b.build_int_mul(idx, self.t64.const_int(crate::ENTRY_SIZE as u64, false), "").unwrap(),
                self.t64.const_int(crate::ENTRY_PREFIX as u64, false),
                "",
            )
            .unwrap();
        let ppp = unsafe { b.build_gep(self.t8, table, &[poff], "").unwrap() };
        let prefix = self.zx(b.build_load(self.t32, ppp, "").unwrap().into_int_value(), self.t64);
        let fits = b.build_int_compare(IntPredicate::ULT, self.add(t, prefix), self.until, "").unwrap();
        let no = b.build_or(none, self.not(fits), "").unwrap();
        self.br_unlikely(no, ret, chk);
        b.position_at_end(chk);
        let sp = unsafe { b.build_gep(self.t8, h, &[self.t64.const_int(crate::HANDLE_STAMP as u64, false)], "").unwrap() };
        let hs = b.build_load(self.t64, sp, "").unwrap().into_int_value();
        let cs = b.build_load(self.t64, self.field(core::mem::offset_of!(Ctx, stamp)), "").unwrap().into_int_value();
        let cur = b.build_int_compare(IntPredicate::EQ, hs, cs, "").unwrap();
        self.br_likely(cur, go, ret);
        b.position_at_end(go);
        let f = b.build_load(self.ptr, h, "f").unwrap().into_pointer_value();
        let fty = self.cx.void_type().fn_type(&[self.ptr.into(), self.ptr.into()], false);
        let call = b.build_indirect_call(fty, f, &[self.cpu.into(), self.ctxp.into()], "").unwrap();
        call.set_tail_call_kind(inkwell::values::LLVMTailCallKind::LLVMTailCallKindMustTail);
        b.build_return(None).unwrap();
        b.position_at_end(ret);
        b.build_return(None).unwrap();
    }

    fn body_bb(&mut self, pc: u16) -> BasicBlock<'ctx> {
        if let Some(&bb) = self.bodies.get(&pc) {
            return bb;
        }
        let bb = self.cx.append_basic_block(self.f, &format!("b{pc:04x}"));
        self.bodies.insert(pc, bb);
        bb
    }

    fn landing(&mut self, pc: u16, check_id: bool) -> BasicBlock<'ctx> {
        if let Some(&bb) = self.landings.get(&(pc, check_id)) {
            return bb;
        }
        let bb = self.cx.append_basic_block(self.f, &format!("l{pc:04x}"));
        self.landings.insert((pc, check_id), bb);
        bb
    }

    /// A block that leaves the function with PC = `pc` (one per address).
    fn exit_bb_for(&mut self, pc: u16) -> BasicBlock<'ctx> {
        if let Some(&bb) = self.exits.get(&pc) {
            return bb;
        }
        let bb = self.cx.append_basic_block(self.f, &format!("x{pc:04x}"));
        let cur = self.b.get_insert_block();
        self.b.position_at_end(bb);
        self.b.build_store(self.epc, self.c16(pc)).unwrap();
        self.b.build_unconditional_branch(self.exit).unwrap();
        self.exits.insert(pc, bb);
        if let Some(c) = cur {
            self.b.position_at_end(c);
        }
        bb
    }

    /// `br cond, t, f` with branch weights saying `cond` is almost always
    /// true (likely) or false (unlikely): exits of the function are rare.
    fn br_weighted(&self, cond: IntValue<'ctx>, t: BasicBlock<'ctx>, f: BasicBlock<'ctx>, wt: u64, wf: u64) {
        let br = self.b.build_conditional_branch(cond, t, f).unwrap();
        let md = self.cx.metadata_node(&[
            self.cx.metadata_string("branch_weights").into(),
            self.t32.const_int(wt, false).into(),
            self.t32.const_int(wf, false).into(),
        ]);
        br.set_metadata(md, self.cx.get_kind_id("prof")).unwrap();
    }

    fn br_likely(&self, cond: IntValue<'ctx>, t: BasicBlock<'ctx>, f: BasicBlock<'ctx>) {
        self.br_weighted(cond, t, f, 2000, 1);
    }

    fn br_unlikely(&self, cond: IntValue<'ctx>, t: BasicBlock<'ctx>, f: BasicBlock<'ctx>) {
        self.br_weighted(cond, t, f, 1, 2000);
    }

    fn new_bb(&self, name: &str) -> BasicBlock<'ctx> {
        self.cx.append_basic_block(self.f, name)
    }

    fn reg_ptr(&self, r: R) -> PointerValue<'ctx> {
        match self.regs[r as usize] {
            Some(a) => a,
            None => self.reg_home(r),
        }
    }

    fn ld(&self, r: R) -> IntValue<'ctx> {
        let (_, _, bits) = reg_field(r);
        self.b.build_load(self.int_ty(bits), self.reg_ptr(r), "").unwrap().into_int_value()
    }

    fn stv(&self, r: R, v: IntValue<'ctx>) {
        self.b.build_store(self.reg_ptr(r), v).unwrap();
    }

    fn c8(&self, v: u8) -> IntValue<'ctx> {
        self.t8.const_int(v as u64, false)
    }
    fn c16(&self, v: u16) -> IntValue<'ctx> {
        self.t16.const_int(v as u64, false)
    }
    fn c32(&self, v: u32) -> IntValue<'ctx> {
        self.t32.const_int(v as u64, false)
    }

    fn add(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_int_add(a, b, "").unwrap()
    }
    fn sub(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_int_sub(a, b, "").unwrap()
    }
    fn and(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_and(a, b, "").unwrap()
    }
    fn or(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_or(a, b, "").unwrap()
    }
    fn xor(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_xor(a, b, "").unwrap()
    }
    fn not(&self, a: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_not(a, "").unwrap()
    }
    fn shl(&self, a: IntValue<'ctx>, n: u64) -> IntValue<'ctx> {
        self.b.build_left_shift(a, a.get_type().const_int(n, false), "").unwrap()
    }
    fn shr(&self, a: IntValue<'ctx>, n: u64) -> IntValue<'ctx> {
        self.b.build_right_shift(a, a.get_type().const_int(n, false), false, "").unwrap()
    }
    fn zx(&self, a: IntValue<'ctx>, ty: IntType<'ctx>) -> IntValue<'ctx> {
        if a.get_type().get_bit_width() == ty.get_bit_width() {
            return a;
        }
        self.b.build_int_z_extend(a, ty, "").unwrap()
    }
    fn sx(&self, a: IntValue<'ctx>, ty: IntType<'ctx>) -> IntValue<'ctx> {
        self.b.build_int_s_extend(a, ty, "").unwrap()
    }
    fn tr(&self, a: IntValue<'ctx>, ty: IntType<'ctx>) -> IntValue<'ctx> {
        if a.get_type().get_bit_width() == ty.get_bit_width() {
            return a;
        }
        self.b.build_int_truncate(a, ty, "").unwrap()
    }
    fn eq(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_int_compare(IntPredicate::EQ, a, b, "").unwrap()
    }
    fn ne(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_int_compare(IntPredicate::NE, a, b, "").unwrap()
    }
    fn ugt(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_int_compare(IntPredicate::UGT, a, b, "").unwrap()
    }
    fn ult(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_int_compare(IntPredicate::ULT, a, b, "").unwrap()
    }
    fn sel(&self, c: IntValue<'ctx>, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        self.b.build_select(c, a, b, "").unwrap().into_int_value()
    }
    fn add64(&self, a: IntValue<'ctx>, n: u64) -> IntValue<'ctx> {
        self.add(a, self.t64.const_int(n, false))
    }
    /// 16-bit from two bytes.
    fn word(&self, lo: IntValue<'ctx>, hi: IntValue<'ctx>) -> IntValue<'ctx> {
        let l = self.zx(lo, self.t16);
        let h = self.shl(self.zx(hi, self.t16), 8);
        self.or(h, l)
    }
    fn hi(&self, v: IntValue<'ctx>) -> IntValue<'ctx> {
        self.tr(self.shr(v, 8), self.t8)
    }
    fn lo(&self, v: IntValue<'ctx>) -> IntValue<'ctx> {
        self.tr(v, self.t8)
    }
    fn nz8(&self, v: IntValue<'ctx>) -> IntValue<'ctx> {
        self.ne(v, self.t8.const_zero())
    }
    /// `cond ? bits : 0` as i8.
    fn bit_if(&self, cond: IntValue<'ctx>, bits: u8) -> IntValue<'ctx> {
        self.sel(cond, self.c8(bits), self.c8(0))
    }

    // ------------------------------------------------------------ cycles

    fn tick(&mut self, n: u32) {
        self.inst_t += n;
        let t = self.ld(R::T);
        self.stv(R::T, self.add64(t, n as u64));
    }

    /// A tick inside a conditional path (not part of the static time).
    fn tick_cond(&mut self, n: u32) {
        let t = self.ld(R::T);
        self.stv(R::T, self.add64(t, n as u64));
    }

    fn inc_r(&mut self) {
        let r = self.ld(R::Rr);
        self.stv(R::Rr, self.add(r, self.c8(1)));
    }

    fn byte(&self, addr: u16) -> u8 {
        self.bytes[addr.wrapping_sub(self.start) as usize]
    }

    fn is_volatile(&self, addr: u16) -> bool {
        self.volatile[addr.wrapping_sub(self.start) as usize]
    }

    /// M1 fetch of an opcode byte (never volatile in compiled code).
    fn fetch_op(&mut self) -> u8 {
        let op = self.byte(self.pc);
        self.tick(4);
        self.inc_r();
        self.pc = self.pc.wrapping_add(1);
        op
    }

    /// The memory byte at `addr` without timing.
    fn peek(&self, addr: IntValue<'ctx>) -> IntValue<'ctx> {
        let slot = self.zx(self.shr(addr, 14), self.t64);
        let base = self.slot_ptr(core::mem::offset_of!(Ctx, read), slot);
        let off = self.zx(self.and(addr, self.c16(0x3FFF)), self.t64);
        // SAFETY (IR): off < 16 KB, the slot is 16 KB.
        let p = unsafe { self.b.build_gep(self.t8, base, &[off], "").unwrap() };
        self.b.build_load(self.t8, p, "m").unwrap().into_int_value()
    }

    fn slot_ptr(&self, field: usize, slot: IntValue<'ctx>) -> PointerValue<'ctx> {
        let f = self.field(field);
        // SAFETY (IR): slot < 4.
        let p = unsafe { self.b.build_gep(self.ptr, f, &[slot], "").unwrap() };
        self.b.build_load(self.ptr, p, "").unwrap().into_pointer_value()
    }

    /// Operand byte at the current PC: 3 T-states, compiled in or read at
    /// run time if volatile.
    fn imm8(&mut self) -> IntValue<'ctx> {
        let pc = self.pc;
        self.tick(3);
        self.pc = pc.wrapping_add(1);
        if self.is_volatile(pc) { self.peek(self.c16(pc)) } else { self.c8(self.byte(pc)) }
    }

    /// Static value of an operand byte, if it is not volatile.
    fn static8(&self, addr: u16) -> Option<u8> {
        (!self.is_volatile(addr)).then(|| self.byte(addr))
    }

    fn imm16(&mut self) -> (IntValue<'ctx>, Option<u16>) {
        let pc = self.pc;
        let s = match (self.static8(pc), self.static8(pc.wrapping_add(1))) {
            (Some(l), Some(h)) => Some(l as u16 | (h as u16) << 8),
            _ => None,
        };
        let l = self.imm8();
        let h = self.imm8();
        (self.word(l, h), s)
    }

    fn rd(&mut self, addr: IntValue<'ctx>) -> IntValue<'ctx> {
        self.tick(3);
        self.peek(addr)
    }

    fn wr(&mut self, addr: IntValue<'ctx>, v: IntValue<'ctx>) {
        self.tick(3);
        self.may_stop = true;
        let slot = self.zx(self.shr(addr, 14), self.t64);
        let off = self.zx(self.and(addr, self.c16(0x3FFF)), self.t64);
        let base = self.slot_ptr(core::mem::offset_of!(Ctx, write), slot);
        // SAFETY (IR): off < 16 KB.
        let p = unsafe { self.b.build_gep(self.t8, base, &[off], "").unwrap() };
        self.b.build_store(p, v).unwrap();
        let code = self.slot_ptr(core::mem::offset_of!(Ctx, code), slot);
        let cp = unsafe { self.b.build_gep(self.t8, code, &[off], "").unwrap() };
        let cb = self.b.build_load(self.t8, cp, "code").unwrap().into_int_value();
        // Branch-free: remember the address of the k-th store, and set bit
        // k of the flag if it went into code.
        let k = self.nstores.min(1);
        self.nstores += 1;
        let arr = self.field(core::mem::offset_of!(Ctx, smc) + 4 * k as usize);
        self.b.build_store(arr, self.zx(addr, self.t32)).unwrap();
        let hit = self.shl(self.zx(self.nz8(cb), self.t8), k as u64);
        let fl = self.b.build_load(self.t8, self.flag, "").unwrap().into_int_value();
        self.b.build_store(self.flag, self.or(fl, hit)).unwrap();
    }

    fn rd16(&mut self, addr: IntValue<'ctx>) -> IntValue<'ctx> {
        let l = self.rd(addr);
        let a1 = self.add(addr, self.c16(1));
        let h = self.rd(a1);
        self.word(l, h)
    }

    fn wr16(&mut self, addr: IntValue<'ctx>, v: IntValue<'ctx>) {
        self.wr(addr, self.lo(v));
        let a1 = self.add(addr, self.c16(1));
        self.wr(a1, self.hi(v));
    }

    fn push(&mut self, v: IntValue<'ctx>) {
        let sp = self.sub(self.ld(R::Sp), self.c16(1));
        self.wr(sp, self.hi(v));
        let sp = self.sub(sp, self.c16(1));
        self.wr(sp, self.lo(v));
        self.stv(R::Sp, sp);
    }

    fn pop(&mut self) -> IntValue<'ctx> {
        let sp = self.ld(R::Sp);
        let l = self.rd(sp);
        let sp1 = self.add(sp, self.c16(1));
        let h = self.rd(sp1);
        self.stv(R::Sp, self.add(sp1, self.c16(1)));
        self.word(l, h)
    }

    fn io_in(&mut self, port: IntValue<'ctx>) -> IntValue<'ctx> {
        self.tick(4);
        let t = self.ld(R::T);
        let t1 = self.sub(t, self.t64.const_int(1, false));
        let fp = self.fn_ptr(jit_in as *const () as usize);
        let r = self
            .b
            .build_indirect_call(self.in_ty, fp, &[self.io.into(), self.zx(port, self.t32).into(), t1.into()], "in")
            .unwrap()
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value();
        self.tr(r, self.t8)
    }

    fn io_out(&mut self, port: IntValue<'ctx>, v: IntValue<'ctx>) {
        self.tick(4);
        self.may_stop = true;
        let t = self.ld(R::T);
        let t1 = self.sub(t, self.t64.const_int(1, false));
        let fp = self.fn_ptr(jit_out as *const () as usize);
        let r = self
            .b
            .build_indirect_call(
                self.out_ty,
                fp,
                &[self.io.into(), self.zx(port, self.t32).into(), self.zx(v, self.t32).into(), t1.into()],
                "out",
            )
            .unwrap()
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value();
        let changed = self.ne(r, self.c32(0));
        let fl = self.b.build_load(self.t8, self.flag, "").unwrap().into_int_value();
        self.b.build_store(self.flag, self.or(fl, self.shl(self.zx(changed, self.t8), 2))).unwrap();
    }

    fn fn_ptr(&self, addr: usize) -> PointerValue<'ctx> {
        self.t64.const_int(addr as u64, false).const_to_pointer(self.ptr)
    }

    // ------------------------------------------------------------ control

    /// Continue at `target` after the current instruction.
    fn goto(&mut self, target: Target<'ctx>) {
        match target {
            Target::Static(pc) => {
                let check_id = (pc >> 14) as usize != self.slot;
                let land = self.landing(pc, check_id);
                if self.may_stop {
                    let fl = self.b.build_load(self.t8, self.flag, "").unwrap().into_int_value();
                    let ex = self.stop_exit(fl, Target::Static(pc));
                    self.br_unlikely(self.nz8(fl), ex, land);
                } else {
                    self.b.build_unconditional_branch(land).unwrap();
                }
            }
            Target::Dyn(v) => {
                if self.may_stop {
                    let fl = self.b.build_load(self.t8, self.flag, "").unwrap().into_int_value();
                    let ex = self.stop_exit(fl, Target::Dyn(v));
                    let go = self.new_bb("dyn");
                    self.br_unlikely(self.nz8(fl), ex, go);
                    self.b.position_at_end(go);
                }
                self.b.build_store(self.dpc, v).unwrap();
                self.b.build_unconditional_branch(self.dispatch).unwrap();
            }
        }
        self.dead = true;
    }

    /// A block that leaves the function after a store into code or a map
    /// change (`fl`, the flag, is non-zero there), continuing at `target`.
    fn stop_exit(&mut self, fl: IntValue<'ctx>, target: Target<'ctx>) -> BasicBlock<'ctx> {
        let cur = self.b.get_insert_block().unwrap();
        let bb = self.new_bb("stopx");
        self.b.position_at_end(bb);
        let nf = self.field(core::mem::offset_of!(Ctx, smc_n));
        self.b.build_store(nf, self.zx(fl, self.t32)).unwrap();
        match target {
            Target::Static(pc) => {
                let ex = self.exit_bb_for(pc);
                self.b.build_unconditional_branch(ex).unwrap();
            }
            Target::Dyn(v) => {
                self.b.build_store(self.epc, v).unwrap();
                self.b.build_unconditional_branch(self.exit).unwrap();
            }
        }
        self.b.position_at_end(cur);
        bb
    }

    /// Leave the function, continuing at `pc` in the dispatcher.
    fn leave(&mut self, pc: u16) {
        let ex = self.exit_bb_for(pc);
        self.b.build_unconditional_branch(ex).unwrap();
        self.dead = true;
    }

    /// After a non-terminating instruction: leave if it stored into code or
    /// changed the memory map.
    fn check_stop(&mut self, next: u16) {
        if !self.may_stop {
            return;
        }
        let fl = self.b.build_load(self.t8, self.flag, "").unwrap().into_int_value();
        let ex = self.stop_exit(fl, Target::Static(next));
        let cont = self.new_bb("go");
        self.br_unlikely(self.nz8(fl), ex, cont);
        self.b.position_at_end(cont);
    }

    /// Branch on `cond` to `taken` (after `extra` T-states and WZ = target
    /// if `set_wz`) or fall through to `next`.
    fn cond_jump(&mut self, cond: IntValue<'ctx>, taken: Target<'ctx>, next: u16, extra: u32, set_wz: bool) {
        let tb = self.new_bb("taken");
        let fb = self.new_bb("not");
        self.b.build_conditional_branch(cond, tb, fb).unwrap();
        self.b.position_at_end(tb);
        if extra > 0 {
            self.tick_cond(extra);
        }
        if set_wz {
            let v = self.target_value(taken);
            self.stv(R::Wz, v);
        }
        self.goto(taken);
        self.b.position_at_end(fb);
        self.goto(Target::Static(next));
    }

    fn target_value(&self, t: Target<'ctx>) -> IntValue<'ctx> {
        match t {
            Target::Static(pc) => self.c16(pc),
            Target::Dyn(v) => v,
        }
    }

    // ------------------------------------------------------------ registers

    fn xy(&self, i: Idx) -> IntValue<'ctx> {
        match i {
            Idx::Hl => self.word(self.ld(R::L), self.ld(R::Hr)),
            Idx::Ix => self.ld(R::Ix),
            Idx::Iy => self.ld(R::Iy),
        }
    }

    fn set_xy(&self, i: Idx, v: IntValue<'ctx>) {
        match i {
            Idx::Hl => {
                self.stv(R::Hr, self.hi(v));
                self.stv(R::L, self.lo(v));
            }
            Idx::Ix => self.stv(R::Ix, v),
            Idx::Iy => self.stv(R::Iy, v),
        }
    }

    fn get_r(&self, i: Idx, r: u8) -> IntValue<'ctx> {
        match r & 7 {
            0 => self.ld(R::B),
            1 => self.ld(R::Cr),
            2 => self.ld(R::D),
            3 => self.ld(R::E),
            4 => match i {
                Idx::Hl => self.ld(R::Hr),
                _ => self.hi(self.xy(i)),
            },
            5 => match i {
                Idx::Hl => self.ld(R::L),
                _ => self.lo(self.xy(i)),
            },
            6 => self.c8(0),
            _ => self.ld(R::A),
        }
    }

    fn set_r(&self, i: Idx, r: u8, v: IntValue<'ctx>) {
        match r & 7 {
            0 => self.stv(R::B, v),
            1 => self.stv(R::Cr, v),
            2 => self.stv(R::D, v),
            3 => self.stv(R::E, v),
            4 => match i {
                Idx::Hl => self.stv(R::Hr, v),
                _ => {
                    let x = self.xy(i);
                    self.set_xy(i, self.or(self.and(x, self.c16(0x00FF)), self.shl(self.zx(v, self.t16), 8)));
                }
            },
            5 => match i {
                Idx::Hl => self.stv(R::L, v),
                _ => {
                    let x = self.xy(i);
                    self.set_xy(i, self.or(self.and(x, self.c16(0xFF00)), self.zx(v, self.t16)));
                }
            },
            6 => {}
            _ => self.stv(R::A, v),
        }
    }

    fn rp(&self, i: Idx, p: u8) -> IntValue<'ctx> {
        match p & 3 {
            0 => self.word(self.ld(R::Cr), self.ld(R::B)),
            1 => self.word(self.ld(R::E), self.ld(R::D)),
            2 => self.xy(i),
            _ => self.ld(R::Sp),
        }
    }

    fn set_rp(&self, i: Idx, p: u8, v: IntValue<'ctx>) {
        match p & 3 {
            0 => {
                self.stv(R::B, self.hi(v));
                self.stv(R::Cr, self.lo(v));
            }
            1 => {
                self.stv(R::D, self.hi(v));
                self.stv(R::E, self.lo(v));
            }
            2 => self.set_xy(i, v),
            _ => self.stv(R::Sp, v),
        }
    }

    fn bc(&self) -> IntValue<'ctx> {
        self.rp(Idx::Hl, 0)
    }
    fn de(&self) -> IntValue<'ctx> {
        self.rp(Idx::Hl, 1)
    }
    fn hl(&self) -> IntValue<'ctx> {
        self.rp(Idx::Hl, 2)
    }
    fn af(&self) -> IntValue<'ctx> {
        self.word(self.ld(R::F), self.ld(R::A))
    }

    fn set_f(&self, f: IntValue<'ctx>) {
        self.stv(R::F, f);
        self.stv(R::Q, f);
    }

    /// (HL), or (IX+d) with the displacement read and 5 internal T-states.
    fn addr_hl(&mut self, i: Idx) -> IntValue<'ctx> {
        if i == Idx::Hl {
            return self.hl();
        }
        let d = self.imm8();
        self.tick(5);
        let a = self.add(self.xy(i), self.sx(d, self.t16));
        self.stv(R::Wz, a);
        a
    }

    fn cond(&self, cc: u8) -> IntValue<'ctx> {
        let f = self.ld(R::F);
        let bit = [Z, Z, C, C, P, P, S, S][cc as usize & 7];
        let set = self.nz8(self.and(f, self.c8(bit)));
        if cc & 1 == 1 { set } else { self.not(set) }
    }

    // ------------------------------------------------------------ ALU

    fn sz53(&self, r: IntValue<'ctx>) -> IntValue<'ctx> {
        let z = self.bit_if(self.eq(r, self.c8(0)), Z);
        self.or(self.and(r, self.c8(S | Y | X)), z)
    }

    /// P if `r` has even parity.
    fn parity(&self, r: IntValue<'ctx>) -> IntValue<'ctx> {
        let pc = self
            .b
            .build_call(self.ctpop8, &[r.into()], "")
            .unwrap()
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_int_value();
        let odd = self.and(pc, self.c8(1));
        self.shl(self.xor(odd, self.c8(1)), 2)
    }

    fn sz53p(&self, r: IntValue<'ctx>) -> IntValue<'ctx> {
        self.or(self.sz53(r), self.parity(r))
    }

    fn add8(&self, v: IntValue<'ctx>, carry: IntValue<'ctx>) {
        let a = self.ld(R::A);
        let r32 = self.add(self.add(self.zx(a, self.t32), self.zx(v, self.t32)), self.zx(carry, self.t32));
        let r = self.tr(r32, self.t8);
        let h = self.and(self.xor(self.xor(a, v), r), self.c8(H));
        let ov = self.and(self.shr(self.and(self.xor(self.xor(a, v), self.c8(0x80)), self.xor(a, r)), 5), self.c8(P));
        let c = self.tr(self.shr(r32, 8), self.t8);
        let f = self.or(self.or(self.sz53(r), h), self.or(ov, c));
        self.stv(R::A, r);
        self.set_f(f);
    }

    fn sub8(&self, v: IntValue<'ctx>, carry: IntValue<'ctx>) {
        let a = self.ld(R::A);
        let r32 = self.sub(self.sub(self.zx(a, self.t32), self.zx(v, self.t32)), self.zx(carry, self.t32));
        let r = self.tr(r32, self.t8);
        let h = self.and(self.xor(self.xor(a, v), r), self.c8(H));
        let ov = self.and(self.shr(self.and(self.xor(a, v), self.xor(a, r)), 5), self.c8(P));
        let c = self.and(self.tr(self.shr(r32, 8), self.t8), self.c8(C));
        let f = self.or(self.or(self.sz53(r), self.c8(N)), self.or(self.or(h, ov), c));
        self.stv(R::A, r);
        self.set_f(f);
    }

    fn cp8(&self, v: IntValue<'ctx>) {
        let a = self.ld(R::A);
        let r32 = self.sub(self.zx(a, self.t32), self.zx(v, self.t32));
        let r = self.tr(r32, self.t8);
        let h = self.and(self.xor(self.xor(a, v), r), self.c8(H));
        let ov = self.and(self.shr(self.and(self.xor(a, v), self.xor(a, r)), 5), self.c8(P));
        let c = self.and(self.tr(self.shr(r32, 8), self.t8), self.c8(C));
        let f = self.or(
            self.or(self.and(self.sz53(r), self.c8(S | Z)), self.and(v, self.c8(X | Y))),
            self.or(self.or(self.c8(N), h), self.or(ov, c)),
        );
        self.set_f(f);
    }

    fn logic8(&self, r: IntValue<'ctx>, h: u8) {
        self.stv(R::A, r);
        self.set_f(self.or(self.sz53p(r), self.c8(h)));
    }

    fn alu(&self, op: u8, v: IntValue<'ctx>) {
        let fc = || self.and(self.ld(R::F), self.c8(C));
        match op & 7 {
            0 => self.add8(v, self.c8(0)),
            1 => self.add8(v, fc()),
            2 => self.sub8(v, self.c8(0)),
            3 => self.sub8(v, fc()),
            4 => self.logic8(self.and(self.ld(R::A), v), H),
            5 => self.logic8(self.xor(self.ld(R::A), v), 0),
            6 => self.logic8(self.or(self.ld(R::A), v), 0),
            _ => self.cp8(v),
        }
    }

    fn inc8(&self, v: IntValue<'ctx>) -> IntValue<'ctx> {
        let r = self.add(v, self.c8(1));
        let hf = self.bit_if(self.eq(self.and(r, self.c8(0x0F)), self.c8(0)), H);
        let pf = self.bit_if(self.eq(r, self.c8(0x80)), P);
        let f = self.or(self.or(self.and(self.ld(R::F), self.c8(C)), self.sz53(r)), self.or(hf, pf));
        self.set_f(f);
        r
    }

    fn dec8(&self, v: IntValue<'ctx>) -> IntValue<'ctx> {
        let r = self.sub(v, self.c8(1));
        let hf = self.bit_if(self.eq(self.and(r, self.c8(0x0F)), self.c8(0x0F)), H);
        let pf = self.bit_if(self.eq(r, self.c8(0x7F)), P);
        let f = self.or(
            self.or(self.and(self.ld(R::F), self.c8(C)), self.or(self.sz53(r), self.c8(N))),
            self.or(hf, pf),
        );
        self.set_f(f);
        r
    }

    fn add16(&self, a: IntValue<'ctx>, b: IntValue<'ctx>) -> IntValue<'ctx> {
        let r = self.add(self.zx(a, self.t32), self.zx(b, self.t32));
        self.stv(R::Wz, self.add(a, self.c16(1)));
        let x = self.zx(self.xor(a, b), self.t32);
        let hf = self.and(self.tr(self.shr(self.xor(x, r), 8), self.t8), self.c8(H));
        let xy = self.and(self.tr(self.shr(r, 8), self.t8), self.c8(X | Y));
        let c = self.tr(self.shr(r, 16), self.t8);
        let f = self.or(self.or(self.and(self.ld(R::F), self.c8(S | Z | P)), xy), self.or(hf, c));
        self.set_f(f);
        self.tr(r, self.t16)
    }

    fn adc_sbc16(&self, b: IntValue<'ctx>, sbc: bool) {
        let hl = self.hl();
        let a = self.zx(hl, self.t32);
        let b = self.zx(b, self.t32);
        let c = self.zx(self.and(self.ld(R::F), self.c8(C)), self.t32);
        let r = if sbc { self.sub(self.sub(a, b), c) } else { self.add(self.add(a, b), c) };
        self.stv(R::Wz, self.add(hl, self.c16(1)));
        let sxy = self.and(self.tr(self.shr(r, 8), self.t8), self.c8(S | X | Y));
        let zf = self.bit_if(self.eq(self.and(r, self.c32(0xFFFF)), self.c32(0)), Z);
        let hf = self.and(self.tr(self.shr(self.xor(self.xor(a, b), r), 8), self.t8), self.c8(H));
        let ovx = if sbc { self.xor(a, b) } else { self.xor(self.xor(a, b), self.c32(0x8000)) };
        let pf = self.and(self.tr(self.shr(self.and(ovx, self.xor(a, r)), 13), self.t8), self.c8(P));
        let cf = self.and(self.tr(self.shr(r, 16), self.t8), self.c8(C));
        let mut f = self.or(self.or(sxy, zf), self.or(self.or(hf, pf), cf));
        if sbc {
            f = self.or(f, self.c8(N));
        }
        self.set_xy(Idx::Hl, self.tr(r, self.t16));
        self.set_f(f);
    }

    fn daa(&self) {
        let a = self.ld(R::A);
        let f = self.ld(R::F);
        let lo = self.and(a, self.c8(0x0F));
        let hset = self.nz8(self.and(f, self.c8(H)));
        let lo_gt9 = self.ugt(lo, self.c8(9));
        let d1 = self.bit_if(self.b.build_or(hset, lo_gt9, "").unwrap(), 0x06);
        let cset = self.nz8(self.and(f, self.c8(C)));
        let big = self.b.build_or(cset, self.ugt(a, self.c8(0x99)), "").unwrap();
        let diff = self.or(d1, self.bit_if(big, 0x60));
        let c = self.bit_if(big, C);
        let nset = self.nz8(self.and(f, self.c8(N)));
        let r_sub = self.sub(a, diff);
        let r_add = self.add(a, diff);
        let r = self.sel(nset, r_sub, r_add);
        let h_sub = self.bit_if(self.b.build_and(hset, self.ult(lo, self.c8(6)), "").unwrap(), H);
        let h_add = self.bit_if(lo_gt9, H);
        let h = self.sel(nset, h_sub, h_add);
        self.stv(R::A, r);
        let nf = self.and(f, self.c8(N));
        self.set_f(self.or(self.or(self.sz53p(r), c), self.or(nf, h)));
    }

    fn scf_ccf(&self, prev_q: IntValue<'ctx>, ccf: bool) {
        let f = self.ld(R::F);
        let a = self.ld(R::A);
        let xy = self.and(self.or(self.xor(prev_q, f), a), self.c8(X | Y));
        let ch = if ccf { self.sel(self.nz8(self.and(f, self.c8(C))), self.c8(H), self.c8(C)) } else { self.c8(C) };
        self.set_f(self.or(self.or(self.and(f, self.c8(S | Z | P)), ch), xy));
    }

    fn rot(&self, y: u8, v: IntValue<'ctx>) -> IntValue<'ctx> {
        let fc = self.and(self.ld(R::F), self.c8(C));
        let hi = self.shr(v, 7);
        let lo1 = self.and(v, self.c8(1));
        let (r, c) = match y & 7 {
            0 => (self.or(self.shl(v, 1), hi), hi),
            1 => (self.or(self.shr(v, 1), self.shl(v, 7)), lo1),
            2 => (self.or(self.shl(v, 1), fc), hi),
            3 => (self.or(self.shr(v, 1), self.shl(fc, 7)), lo1),
            4 => (self.shl(v, 1), hi),
            5 => (self.or(self.shr(v, 1), self.and(v, self.c8(0x80))), lo1),
            6 => (self.or(self.shl(v, 1), self.c8(1)), hi),
            _ => (self.shr(v, 1), lo1),
        };
        self.set_f(self.or(self.sz53p(r), c));
        r
    }

    fn cb_op(&self, op: u8, v: IntValue<'ctx>) -> IntValue<'ctx> {
        let y = (op >> 3) & 7;
        match op >> 6 {
            0 => self.rot(y, v),
            2 => self.and(v, self.c8(!(1u8 << y))),
            _ => self.or(v, self.c8(1u8 << y)),
        }
    }

    fn bit(&self, y: u8, v: IntValue<'ctx>, xy: IntValue<'ctx>) {
        let r = self.and(v, self.c8(1u8 << y));
        let nz = self.nz8(r);
        let s = if y == 7 { S } else { 0 };
        let sz = self.sel(nz, self.c8(s), self.c8(Z | P));
        let f = self.or(
            self.or(self.and(self.ld(R::F), self.c8(C)), self.c8(H)),
            self.or(sz, self.and(xy, self.c8(X | Y))),
        );
        self.set_f(f);
    }

    // ------------------------------------------------------------ blocks

    fn block(&mut self, blk: &BlockPlan, is_stop: &dyn Fn(u16) -> bool) -> BlockOut {
        self.slot = blk.slot;
        self.start = blk.start;
        self.bytes = blk.bytes.clone();
        self.volatile = blk.volatile.clone();
        self.dead = false;
        self.ei_zero = false;
        self.ldair_zero = false;
        let mut prefix_t = 0;
        let n = blk.insts.len();
        for (k, ip) in blk.insts.iter().enumerate() {
            self.pc = ip.pc;
            self.inst_t = 0;
            self.may_stop = false;
            self.nstores = 0;
            let next = ip.pc.wrapping_add(ip.info.len as u16);
            self.inst(ip, next, is_stop);
            assert_eq!(self.pc, next, "z80-jit: decoder and translator disagree on the length at {:04x}", ip.pc);
            if k + 1 < n {
                prefix_t += self.inst_t;
                assert!(!self.dead, "terminator inside block at {:04x}", ip.pc);
                self.check_stop(next);
            } else if !self.dead {
                // The block was cut (length, stop point, uncompiled
                // instruction, slot end): continue at the next address.
                self.goto(Target::Static(next));
            }
        }
        BlockOut { prefix_t }
    }

    /// One instruction, as `Z80::step` runs it.
    fn inst(&mut self, ip: &InstPlan, next: u16, is_stop: &dyn Fn(u16) -> bool) {
        if ip.info.flow == Flow::Repeat {
            return self.repeat(ip, next, is_stop);
        }
        let prev_q = self.ld(R::Q);
        self.preamble();
        let op = self.fetch_op();
        match op {
            0xDD | 0xFD => self.prefixed(op, next),
            _ => self.exec(Idx::Hl, op, prev_q, next),
        }
    }

    /// What `step` does before every instruction.
    fn preamble(&mut self) {
        self.stv(R::Q, self.c8(0));
        if !self.ei_zero {
            self.stv(R::Ei, self.c8(0));
            self.ei_zero = true;
        }
        if !self.ldair_zero {
            self.stv(R::LdAir, self.c8(0));
            self.ldair_zero = true;
        }
    }

    fn prefixed(&mut self, first: u8, next: u16) {
        let mut idx = if first == 0xDD { Idx::Ix } else { Idx::Iy };
        loop {
            let op = self.fetch_op();
            match op {
                0xDD => idx = Idx::Ix,
                0xFD => idx = Idx::Iy,
                0xED => return self.exec_ed(),
                _ => return self.exec(idx, op, self.c8(0), next),
            }
        }
    }

    fn exec(&mut self, i: Idx, op: u8, prev_q: IntValue<'ctx>, next: u16) {
        match op {
            0x00 | 0x40 | 0x49 | 0x52 | 0x5B | 0x64 | 0x6D | 0x7F => {}
            0x01 | 0x11 | 0x21 | 0x31 => {
                let (v, _) = self.imm16();
                self.set_rp(i, op >> 4, v);
            }
            0x02 | 0x12 => {
                let rp = if op == 0x02 { self.bc() } else { self.de() };
                let a = self.ld(R::A);
                self.wr(rp, a);
                let w = self.or(self.and(self.add(rp, self.c16(1)), self.c16(0x00FF)), self.shl(self.zx(a, self.t16), 8));
                self.stv(R::Wz, w);
            }
            0x03 | 0x13 | 0x23 | 0x33 => {
                self.tick(2);
                let v = self.add(self.rp(i, op >> 4), self.c16(1));
                self.set_rp(i, op >> 4, v);
            }
            0x0B | 0x1B | 0x2B | 0x3B => {
                self.tick(2);
                let v = self.sub(self.rp(i, op >> 4), self.c16(1));
                self.set_rp(i, op >> 4, v);
            }
            0x04 | 0x0C | 0x14 | 0x1C | 0x24 | 0x2C | 0x34 | 0x3C | 0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D
            | 0x35 | 0x3D => {
                let r = (op >> 3) & 7;
                let dec = op & 1 == 1;
                if r == 6 {
                    let a = self.addr_hl(i);
                    let v = self.rd(a);
                    self.tick(1);
                    let v = if dec { self.dec8(v) } else { self.inc8(v) };
                    self.wr(a, v);
                } else {
                    let v = self.get_r(i, r);
                    let v = if dec { self.dec8(v) } else { self.inc8(v) };
                    self.set_r(i, r, v);
                }
            }
            0x06 | 0x0E | 0x16 | 0x1E | 0x26 | 0x2E | 0x36 | 0x3E => {
                let r = (op >> 3) & 7;
                if r != 6 {
                    let n = self.imm8();
                    self.set_r(i, r, n);
                } else if i == Idx::Hl {
                    let n = self.imm8();
                    let hl = self.hl();
                    self.wr(hl, n);
                } else {
                    let d = self.imm8();
                    let n = self.imm8();
                    self.tick(2);
                    let a = self.add(self.xy(i), self.sx(d, self.t16));
                    self.stv(R::Wz, a);
                    self.wr(a, n);
                }
            }
            0x07 => {
                let a = self.ld(R::A);
                let r = self.or(self.shl(a, 1), self.shr(a, 7));
                self.stv(R::A, r);
                let f = self.or(self.and(self.ld(R::F), self.c8(S | Z | P)), self.and(r, self.c8(X | Y | C)));
                self.set_f(f);
            }
            0x0F => {
                let a = self.ld(R::A);
                let r = self.or(self.shr(a, 1), self.shl(a, 7));
                self.stv(R::A, r);
                let f = self.or(
                    self.or(self.and(self.ld(R::F), self.c8(S | Z | P)), self.and(r, self.c8(X | Y))),
                    self.and(a, self.c8(C)),
                );
                self.set_f(f);
            }
            0x17 => {
                let a = self.ld(R::A);
                let f = self.ld(R::F);
                let r = self.or(self.shl(a, 1), self.and(f, self.c8(C)));
                self.stv(R::A, r);
                let nf =
                    self.or(self.or(self.and(f, self.c8(S | Z | P)), self.and(r, self.c8(X | Y))), self.shr(a, 7));
                self.set_f(nf);
            }
            0x1F => {
                let a = self.ld(R::A);
                let f = self.ld(R::F);
                let r = self.or(self.shr(a, 1), self.shl(self.and(f, self.c8(C)), 7));
                self.stv(R::A, r);
                let nf = self.or(
                    self.or(self.and(f, self.c8(S | Z | P)), self.and(r, self.c8(X | Y))),
                    self.and(a, self.c8(C)),
                );
                self.set_f(nf);
            }
            0x08 => {
                let af = self.af();
                let alt = self.ld(R::Af_);
                self.stv(R::A, self.hi(alt));
                self.stv(R::F, self.lo(alt));
                self.stv(R::Af_, af);
            }
            0x09 | 0x19 | 0x29 | 0x39 => {
                self.tick(7);
                let r = self.add16(self.xy(i), self.rp(i, op >> 4));
                self.set_xy(i, r);
            }
            0x0A | 0x1A => {
                let rp = if op == 0x0A { self.bc() } else { self.de() };
                let v = self.rd(rp);
                self.stv(R::A, v);
                self.stv(R::Wz, self.add(rp, self.c16(1)));
            }
            0x10 => {
                self.tick(1);
                let dpc = self.pc;
                let d = self.imm8();
                let b = self.sub(self.ld(R::B), self.c8(1));
                self.stv(R::B, b);
                let target = match self.static8(dpc) {
                    Some(e) => Target::Static(next.wrapping_add(e as i8 as u16)),
                    None => Target::Dyn(self.add(self.c16(next), self.sx(d, self.t16))),
                };
                let cond = self.nz8(b);
                self.cond_jump(cond, target, next, 5, true);
            }
            0x18 | 0x20 | 0x28 | 0x30 | 0x38 => {
                let dpc = self.pc;
                let d = self.imm8();
                let target = match self.static8(dpc) {
                    Some(e) => Target::Static(next.wrapping_add(e as i8 as u16)),
                    None => Target::Dyn(self.add(self.c16(next), self.sx(d, self.t16))),
                };
                if op == 0x18 {
                    self.tick(5);
                    let v = self.target_value(target);
                    self.stv(R::Wz, v);
                    self.goto(target);
                } else {
                    let cond = self.cond((op >> 3) & 3);
                    self.cond_jump(cond, target, next, 5, true);
                }
            }
            0x22 => {
                let (nn, _) = self.imm16();
                let v = self.xy(i);
                self.wr16(nn, v);
                self.stv(R::Wz, self.add(nn, self.c16(1)));
            }
            0x2A => {
                let (nn, _) = self.imm16();
                let v = self.rd16(nn);
                self.set_xy(i, v);
                self.stv(R::Wz, self.add(nn, self.c16(1)));
            }
            0x27 => self.daa(),
            0x2F => {
                let a = self.not(self.ld(R::A));
                self.stv(R::A, a);
                let f = self.or(
                    self.or(self.and(self.ld(R::F), self.c8(S | Z | P | C)), self.c8(H | N)),
                    self.and(a, self.c8(X | Y)),
                );
                self.set_f(f);
            }
            0x32 => {
                let (nn, _) = self.imm16();
                let a = self.ld(R::A);
                self.wr(nn, a);
                let w = self.or(self.and(self.add(nn, self.c16(1)), self.c16(0x00FF)), self.shl(self.zx(a, self.t16), 8));
                self.stv(R::Wz, w);
            }
            0x3A => {
                let (nn, _) = self.imm16();
                let v = self.rd(nn);
                self.stv(R::A, v);
                self.stv(R::Wz, self.add(nn, self.c16(1)));
            }
            0x37 => self.scf_ccf(prev_q, false),
            0x3F => self.scf_ccf(prev_q, true),
            0x76 => {
                self.stv(R::Halted, self.c8(1));
                self.leave(next);
            }
            0x40..=0x7F => {
                let d = (op >> 3) & 7;
                let r = op & 7;
                if r == 6 {
                    let a = self.addr_hl(i);
                    let v = self.rd(a);
                    self.set_r(Idx::Hl, d, v);
                } else if d == 6 {
                    let a = self.addr_hl(i);
                    let v = self.get_r(Idx::Hl, r);
                    self.wr(a, v);
                } else {
                    let v = self.get_r(i, r);
                    self.set_r(i, d, v);
                }
            }
            0x80..=0xBF => {
                let r = op & 7;
                let v = if r == 6 {
                    let a = self.addr_hl(i);
                    self.rd(a)
                } else {
                    self.get_r(i, r)
                };
                self.alu((op >> 3) & 7, v);
            }
            0xC0 | 0xC8 | 0xD0 | 0xD8 | 0xE0 | 0xE8 | 0xF0 | 0xF8 => {
                self.tick(1);
                let cond = self.cond((op >> 3) & 7);
                let tb = self.new_bb("ret");
                let fb = self.new_bb("noret");
                self.b.build_conditional_branch(cond, tb, fb).unwrap();
                self.b.position_at_end(tb);
                // The pop's 6 T-states are conditional.
                let saved = self.inst_t;
                let pc = self.pop();
                self.inst_t = saved;
                self.stv(R::Wz, pc);
                self.goto(Target::Dyn(pc));
                self.b.position_at_end(fb);
                self.goto(Target::Static(next));
            }
            0xC1 | 0xD1 | 0xE1 | 0xF1 => {
                let v = self.pop();
                if op == 0xF1 {
                    self.stv(R::A, self.hi(v));
                    self.stv(R::F, self.lo(v));
                } else {
                    self.set_rp(i, (op >> 4) & 3, v);
                }
            }
            0xC2 | 0xCA | 0xD2 | 0xDA | 0xE2 | 0xEA | 0xF2 | 0xFA | 0xC3 => {
                let (nn, s) = self.imm16();
                self.stv(R::Wz, nn);
                let target = match s {
                    Some(t) => Target::Static(t),
                    None => Target::Dyn(nn),
                };
                if op == 0xC3 {
                    self.goto(target);
                } else {
                    let cond = self.cond((op >> 3) & 7);
                    self.cond_jump(cond, target, next, 0, false);
                }
            }
            0xC4 | 0xCC | 0xD4 | 0xDC | 0xE4 | 0xEC | 0xF4 | 0xFC | 0xCD => {
                let (nn, s) = self.imm16();
                self.stv(R::Wz, nn);
                let target = match s {
                    Some(t) => Target::Static(t),
                    None => Target::Dyn(nn),
                };
                if op == 0xCD {
                    self.tick(1);
                    self.push(self.c16(next));
                    self.goto(target);
                } else {
                    let cond = self.cond((op >> 3) & 7);
                    let tb = self.new_bb("call");
                    let fb = self.new_bb("nocall");
                    self.b.build_conditional_branch(cond, tb, fb).unwrap();
                    self.b.position_at_end(tb);
                    let saved = self.inst_t;
                    self.tick(1);
                    self.push(self.c16(next));
                    self.inst_t = saved;
                    self.goto(target);
                    self.b.position_at_end(fb);
                    self.goto(Target::Static(next));
                }
            }
            0xC5 | 0xD5 | 0xE5 | 0xF5 => {
                self.tick(1);
                let v = if op == 0xF5 { self.af() } else { self.rp(i, (op >> 4) & 3) };
                self.push(v);
            }
            0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE => {
                let v = self.imm8();
                self.alu((op >> 3) & 7, v);
            }
            0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => {
                self.tick(1);
                self.push(self.c16(next));
                let n = (op & 0x38) as u16;
                self.stv(R::Wz, self.c16(n));
                self.goto(Target::Static(n));
            }
            0xC9 => {
                let pc = self.pop();
                self.stv(R::Wz, pc);
                self.goto(Target::Dyn(pc));
            }
            0xCB => {
                if i == Idx::Hl {
                    self.exec_cb()
                } else {
                    self.exec_xycb(i)
                }
            }
            0xD3 => {
                let n = self.imm8();
                let a = self.ld(R::A);
                self.io_out(self.word(n, a), a);
                self.stv(R::Wz, self.word(self.add(n, self.c8(1)), a));
            }
            0xD9 => {
                for (r8h, r8l, alt) in [(R::B, R::Cr, R::Bc_), (R::D, R::E, R::De_), (R::Hr, R::L, R::Hl_)] {
                    let cur = self.word(self.ld(r8l), self.ld(r8h));
                    let a = self.ld(alt);
                    self.stv(r8h, self.hi(a));
                    self.stv(r8l, self.lo(a));
                    self.stv(alt, cur);
                }
            }
            0xDB => {
                let n = self.imm8();
                let port = self.word(n, self.ld(R::A));
                let v = self.io_in(port);
                self.stv(R::A, v);
                self.stv(R::Wz, self.add(port, self.c16(1)));
            }
            0xE3 => {
                let sp = self.ld(R::Sp);
                let l = self.rd(sp);
                let sp1 = self.add(sp, self.c16(1));
                let h = self.rd(sp1);
                self.tick(1);
                let v = self.xy(i);
                self.wr(sp1, self.hi(v));
                self.wr(sp, self.lo(v));
                self.tick(2);
                let w = self.word(l, h);
                self.stv(R::Wz, w);
                self.set_xy(i, w);
            }
            0xE9 => {
                let v = self.xy(i);
                self.goto(Target::Dyn(v));
            }
            0xEB => {
                let de = self.de();
                let hl = self.hl();
                self.set_rp(Idx::Hl, 1, hl);
                self.set_rp(Idx::Hl, 2, de);
            }
            0xED => self.exec_ed(),
            0xF3 => {
                self.stv(R::Iff1, self.c8(0));
                self.stv(R::Iff2, self.c8(0));
            }
            0xF9 => {
                self.tick(2);
                let v = self.xy(i);
                self.stv(R::Sp, v);
            }
            0xFB => {
                self.stv(R::Iff1, self.c8(1));
                self.stv(R::Iff2, self.c8(1));
                self.stv(R::Ei, self.c8(1));
                self.leave(next);
            }
            0xDD | 0xFD => unreachable!("prefix chains are handled by prefixed()"),
        }
    }

    fn exec_cb(&mut self) {
        let op = self.fetch_op();
        let r = op & 7;
        let y = (op >> 3) & 7;
        if r == 6 {
            let a = self.hl();
            let v = self.rd(a);
            self.tick(1);
            if op >> 6 == 1 {
                let w = self.hi(self.ld(R::Wz));
                self.bit(y, v, w);
            } else {
                let v = self.cb_op(op, v);
                self.wr(a, v);
            }
        } else {
            let v = self.get_r(Idx::Hl, r);
            if op >> 6 == 1 {
                self.bit(y, v, v);
            } else {
                let v = self.cb_op(op, v);
                self.set_r(Idx::Hl, r, v);
            }
        }
    }

    fn exec_xycb(&mut self, i: Idx) {
        let d = self.imm8();
        // The opcode byte: an ordinary read (3 T, no R increment).
        let op = self.byte(self.pc);
        self.tick(3);
        self.tick(2);
        self.pc = self.pc.wrapping_add(1);
        let a = self.add(self.xy(i), self.sx(d, self.t16));
        self.stv(R::Wz, a);
        let v = self.rd(a);
        self.tick(1);
        if op >> 6 == 1 {
            let h = self.hi(a);
            self.bit((op >> 3) & 7, v, h);
            return;
        }
        let v = self.cb_op(op, v);
        self.wr(a, v);
        self.set_r(Idx::Hl, op & 7, v);
    }

    fn exec_ed(&mut self) {
        let op = self.fetch_op();
        match op {
            0x40 | 0x48 | 0x50 | 0x58 | 0x60 | 0x68 | 0x70 | 0x78 => {
                let bc = self.bc();
                let v = self.io_in(bc);
                self.stv(R::Wz, self.add(bc, self.c16(1)));
                let f = self.or(self.and(self.ld(R::F), self.c8(C)), self.sz53p(v));
                self.set_f(f);
                self.set_r(Idx::Hl, (op >> 3) & 7, v);
            }
            0x41 | 0x49 | 0x51 | 0x59 | 0x61 | 0x69 | 0x71 | 0x79 => {
                let bc = self.bc();
                let v = self.get_r(Idx::Hl, (op >> 3) & 7);
                self.io_out(bc, v);
                self.stv(R::Wz, self.add(bc, self.c16(1)));
            }
            0x42 | 0x52 | 0x62 | 0x72 => {
                self.tick(7);
                let v = self.rp(Idx::Hl, op >> 4);
                self.adc_sbc16(v, true);
            }
            0x4A | 0x5A | 0x6A | 0x7A => {
                self.tick(7);
                let v = self.rp(Idx::Hl, op >> 4);
                self.adc_sbc16(v, false);
            }
            0x43 | 0x53 | 0x63 | 0x73 => {
                let (nn, _) = self.imm16();
                let v = self.rp(Idx::Hl, op >> 4);
                self.wr16(nn, v);
                self.stv(R::Wz, self.add(nn, self.c16(1)));
            }
            0x4B | 0x5B | 0x6B | 0x7B => {
                let (nn, _) = self.imm16();
                let v = self.rd16(nn);
                self.set_rp(Idx::Hl, op >> 4, v);
                self.stv(R::Wz, self.add(nn, self.c16(1)));
            }
            0x44 | 0x4C | 0x54 | 0x5C | 0x64 | 0x6C | 0x74 | 0x7C => {
                let v = self.ld(R::A);
                self.stv(R::A, self.c8(0));
                self.sub8(v, self.c8(0));
            }
            0x45 | 0x4D | 0x55 | 0x5D | 0x65 | 0x6D | 0x75 | 0x7D => {
                self.stv(R::Iff1, self.ld(R::Iff2));
                let pc = self.pop();
                self.stv(R::Wz, pc);
                self.goto(Target::Dyn(pc));
            }
            0x46 | 0x4E | 0x66 | 0x6E => self.stv(R::Im, self.c8(0)),
            0x56 | 0x76 => self.stv(R::Im, self.c8(1)),
            0x5E | 0x7E => self.stv(R::Im, self.c8(2)),
            0x47 => {
                self.tick(1);
                self.stv(R::I, self.ld(R::A));
            }
            0x4F => {
                self.tick(1);
                let a = self.ld(R::A);
                self.stv(R::Rr, a);
                self.stv(R::R7, a);
            }
            0x57 | 0x5F => {
                self.tick(1);
                let v = if op == 0x57 {
                    self.ld(R::I)
                } else {
                    self.or(self.and(self.ld(R::R7), self.c8(0x80)), self.and(self.ld(R::Rr), self.c8(0x7F)))
                };
                self.stv(R::A, v);
                let pv = self.bit_if(self.nz8(self.ld(R::Iff2)), P);
                let f = self.or(self.or(self.and(self.ld(R::F), self.c8(C)), self.sz53(v)), pv);
                self.set_f(f);
                self.stv(R::LdAir, self.c8(1));
                self.ldair_zero = false;
            }
            0x67 | 0x6F => {
                let a = self.hl();
                let v = self.rd(a);
                self.tick(4);
                let acc = self.ld(R::A);
                let (m, acc2) = if op == 0x67 {
                    (
                        self.or(self.shl(acc, 4), self.shr(v, 4)),
                        self.or(self.and(acc, self.c8(0xF0)), self.and(v, self.c8(0x0F))),
                    )
                } else {
                    (
                        self.or(self.shl(v, 4), self.and(acc, self.c8(0x0F))),
                        self.or(self.and(acc, self.c8(0xF0)), self.shr(v, 4)),
                    )
                };
                self.wr(a, m);
                self.stv(R::A, acc2);
                let f = self.or(self.and(self.ld(R::F), self.c8(C)), self.sz53p(acc2));
                self.set_f(f);
                self.stv(R::Wz, self.add(a, self.c16(1)));
            }
            0xA0..=0xA3 | 0xA8..=0xAB => {
                // LDI/LDD/CPI/CPD/INI/IND/OUTI/OUTD (non-repeating).
                let (f, _, _) = self.block_iter(op);
                self.set_f(f);
            }
            0xB0..=0xB3 | 0xB8..=0xBB => unreachable!("repeat instructions are handled by repeat()"),
            _ => {}
        }
    }

    /// One iteration of a block instruction (after its two M1 cycles).
    /// Returns (F, repeat condition, byte transferred) where F is the flags
    /// of a final iteration.
    fn block_iter(&mut self, op: u8) -> (IntValue<'ctx>, IntValue<'ctx>, IntValue<'ctx>) {
        let dec = op & 0x08 != 0;
        let step16 = |s: &Self, v: IntValue<'ctx>| {
            if dec { s.sub(v, s.c16(1)) } else { s.add(v, s.c16(1)) }
        };
        match op & 3 {
            0 => {
                // LDI / LDD
                let hl = self.hl();
                let v = self.rd(hl);
                let de = self.de();
                self.wr(de, v);
                self.tick(2);
                self.set_rp(Idx::Hl, 2, step16(self, hl));
                self.set_rp(Idx::Hl, 1, step16(self, de));
                let bc = self.sub(self.bc(), self.c16(1));
                self.set_rp(Idx::Hl, 0, bc);
                let n = self.add(v, self.ld(R::A));
                let bcnz = self.ne(bc, self.c16(0));
                let f = self.or(
                    self.or(self.and(self.ld(R::F), self.c8(S | Z | C)), self.bit_if(bcnz, P)),
                    self.or(self.and(n, self.c8(X)), self.and(self.shl(n, 4), self.c8(Y))),
                );
                (f, bcnz, v)
            }
            1 => {
                // CPI / CPD
                let hl = self.hl();
                let v = self.rd(hl);
                self.tick(5);
                let a = self.ld(R::A);
                let r = self.sub(a, v);
                let h = self.and(self.xor(self.xor(a, v), r), self.c8(H));
                let n = self.sub(r, self.shr(h, 4));
                self.set_rp(Idx::Hl, 2, step16(self, hl));
                let wz = self.ld(R::Wz);
                self.stv(R::Wz, step16(self, wz));
                let bc = self.sub(self.bc(), self.c16(1));
                self.set_rp(Idx::Hl, 0, bc);
                let bcnz = self.ne(bc, self.c16(0));
                let rz = self.eq(r, self.c8(0));
                let f = self.or(
                    self.or(
                        self.or(self.and(self.ld(R::F), self.c8(C)), self.c8(N)),
                        self.or(self.and(r, self.c8(S)), self.bit_if(rz, Z)),
                    ),
                    self.or(
                        self.or(h, self.bit_if(bcnz, P)),
                        self.or(self.and(n, self.c8(X)), self.and(self.shl(n, 4), self.c8(Y))),
                    ),
                );
                let rep = self.b.build_and(bcnz, self.not(rz), "").unwrap();
                (f, rep, v)
            }
            2 => {
                // INI / IND
                self.tick(1);
                let bc = self.bc();
                let v = self.io_in(bc);
                let c = self.ld(R::Cr);
                let (wz, c1) = if dec {
                    (self.sub(bc, self.c16(1)), self.sub(c, self.c8(1)))
                } else {
                    (self.add(bc, self.c16(1)), self.add(c, self.c8(1)))
                };
                self.stv(R::Wz, wz);
                let b = self.sub(self.ld(R::B), self.c8(1));
                self.stv(R::B, b);
                let hl = self.hl();
                self.wr(hl, v);
                self.set_rp(Idx::Hl, 2, step16(self, hl));
                let k = self.add(self.zx(v, self.t16), self.zx(c1, self.t16));
                let f = self.io_block_flags(v, k);
                (f, self.nz8(b), v)
            }
            _ => {
                // OUTI / OUTD
                self.tick(1);
                let hl = self.hl();
                let v = self.rd(hl);
                let b = self.sub(self.ld(R::B), self.c8(1));
                self.stv(R::B, b);
                let bc = self.bc();
                self.io_out(bc, v);
                self.set_rp(Idx::Hl, 2, step16(self, hl));
                self.stv(R::Wz, step16(self, bc));
                let k = self.add(self.zx(v, self.t16), self.zx(self.ld(R::L), self.t16));
                let f = self.io_block_flags(v, k);
                (f, self.nz8(b), v)
            }
        }
    }

    fn io_block_flags(&self, v: IntValue<'ctx>, k: IntValue<'ctx>) -> IntValue<'ctx> {
        let b = self.ld(R::B);
        let nf = self.and(self.shr(v, 6), self.c8(N));
        let hc = self.bit_if(self.ugt(k, self.c16(0xFF)), H | C);
        let p = self.parity(self.xor(self.and(self.tr(k, self.t8), self.c8(7)), b));
        self.or(self.or(self.sz53(b), nf), self.or(hc, p))
    }

    fn io_repeat_flags(&self, f: IntValue<'ctx>, v: IntValue<'ctx>) -> IntValue<'ctx> {
        let b = self.ld(R::B);
        let cset = self.nz8(self.and(f, self.c8(C)));
        // C set:
        let fh = self.and(f, self.c8(!H));
        let neg = self.nz8(self.and(v, self.c8(0x80)));
        let pm = self.xor(self.parity(self.and(self.sub(b, self.c8(1)), self.c8(7))), self.c8(P));
        let hm = self.bit_if(self.eq(self.and(b, self.c8(0x0F)), self.c8(0)), H);
        let fneg = self.or(self.xor(fh, pm), hm);
        let pp = self.xor(self.parity(self.and(self.add(b, self.c8(1)), self.c8(7))), self.c8(P));
        let hp = self.bit_if(self.eq(self.and(b, self.c8(0x0F)), self.c8(0x0F)), H);
        let fpos = self.or(self.xor(fh, pp), hp);
        let fc = self.sel(neg, fneg, fpos);
        // C clear:
        let pn = self.xor(self.parity(self.and(b, self.c8(7))), self.c8(P));
        let fnc = self.xor(f, pn);
        self.sel(cset, fc, fnc)
    }

    /// LDIR / LDDR / CPIR / CPDR / INIR / INDR / OTIR / OTDR, possibly with
    /// DD/FD prefixes in front. Repeats inside the function when it can.
    fn repeat(&mut self, ip: &InstPlan, next: u16, is_stop: &dyn Fn(u16) -> bool) {
        // The repeated instruction is the ED xx at next - 2 (a prefix is
        // only executed the first time).
        let me = next.wrapping_sub(2);
        let looping = ip.info.prefixes == 0 && !is_stop(me);
        let head = self.new_bb("rep");
        self.b.build_unconditional_branch(head).unwrap();
        self.b.position_at_end(head);
        self.preamble();
        // Prefixes (first time only), then ED and the opcode.
        let mut op = self.fetch_op();
        while op == 0xDD || op == 0xFD {
            op = self.fetch_op();
        }
        debug_assert_eq!(op, 0xED);
        let op = self.fetch_op();
        let (f, rep, v) = self.block_iter(op);
        let rb = self.new_bb("again");
        let fb = self.new_bb("done");
        self.b.build_conditional_branch(rep, rb, fb).unwrap();
        // Final iteration.
        self.b.position_at_end(fb);
        self.set_f(f);
        self.goto(Target::Static(next));
        // Repeat: PC back to the instruction.
        self.b.position_at_end(rb);
        self.tick_cond(5);
        self.stv(R::Wz, self.c16(me.wrapping_add(1)));
        let mut f2 = self.or(self.and(f, self.c8(!(X | Y))), self.c8(((me >> 8) as u8) & (X | Y)));
        if op & 2 != 0 {
            f2 = self.io_repeat_flags(f2, v);
        }
        self.set_f(f2);
        if !looping {
            // Stored into code or not, the dispatcher continues at `me`.
            if self.may_stop {
                let fl = self.b.build_load(self.t8, self.flag, "").unwrap().into_int_value();
                let nf = self.field(core::mem::offset_of!(Ctx, smc_n));
                self.b.build_store(nf, self.zx(fl, self.t32)).unwrap();
            }
            self.leave(me);
            return;
        }
        if self.may_stop {
            self.check_stop(me);
        }
        let t = self.ld(R::T);
        let more = self.ult(t, self.until);
        let ex = self.exit_bb_for(me);
        self.br_likely(more, head, ex);
        self.dead = true;
    }
}
