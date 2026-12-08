//! `extern "C"` entry points called by the generated code. Every function
//! takes the runtime first; fallible ones record the report in `rt.h.err`
//! (checked by the caller after the call).

#![allow(clippy::missing_safety_doc)]

use std::time::Instant;

use crate::eval::{Ev, Val};
use crate::num;
use crate::parse::BinOp;
use crate::rt::*;
use crate::screen::{BORDCR, FLAGS};

type RtP = *mut Rt;

/// Run a runtime function; a panic (a bug) becomes report "C" instead of
/// unwinding into generated code (which would abort the process).
#[inline]
fn guard<T: Default>(r: RtP, f: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(_) => {
            let rt = unsafe { &mut *r };
            rt.h.err = E_NONSENSE as u32 + 1;
            T::default()
        }
    }
}

#[inline]
fn rt<'a>(p: RtP) -> &'a mut Rt {
    unsafe { &mut *p }
}

#[inline]
fn res<T: Default>(r: RtP, v: Result<T, u8>) -> T {
    match v {
        Ok(x) => x,
        Err(e) => {
            rt(r).set_error(e);
            T::default()
        }
    }
}

/// Decode subscript groups passed as (kinds, values).
pub fn decode_subs(kinds: *const u8, nk: u32, vals: *const f64) -> Vec<Vec<SubVal>> {
    if nk == 0 || kinds.is_null() {
        return Vec::new();
    }
    let k = unsafe { std::slice::from_raw_parts(kinds, nk as usize) };
    let mut vi = 0usize;
    let mut take = || {
        let v = unsafe { *vals.add(vi) };
        vi += 1;
        v
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < k.len() {
        let n = k[i] as usize;
        i += 1;
        let mut g = Vec::with_capacity(n);
        for _ in 0..n {
            let item = match k[i] {
                0 => SubVal::Num(take()),
                1 => {
                    let a = take();
                    let b = take();
                    SubVal::Range(Some(a), Some(b))
                }
                2 => SubVal::Range(Some(take()), None),
                3 => SubVal::Range(None, Some(take())),
                _ => SubVal::Range(None, None),
            };
            i += 1;
            g.push(item);
        }
        out.push(g);
    }
    out
}

// ------------------------------------------------ control

/// Budget exhausted: 0 continue, 1 suspend (running), 2 suspend
/// (waiting for input), 3 BREAK.
pub extern "C" fn rt_check(r: RtP) -> u32 {
    guard(r, move || {
    let rt = rt(r);
    rt.h.budget = BUDGET;
    if rt.break_pressed() {
        return 3;
    }
    if rt.throttle.is_some() {
        // the frame's allowance is used up: continue next frame
        return 1;
    }
    if rt.polls > 64 {
        return 2;
    }
    if Instant::now() >= rt.deadline {
        return 1;
    }
    0
    })
}

pub extern "C" fn rt_error_at(r: RtP, k: u32) {
    guard(r, move || {
    let rt = rt(r);
    let code = (rt.h.err as u8).wrapping_sub(1);
    let (line, stmt) = rt.positions[k as usize];
    rt.print_report(code, line, stmt);
    })
}

pub extern "C" fn rt_finish_ok(r: RtP, k: u32) {
    guard(r, move || {
    let rt = rt(r);
    let (line, stmt) = rt.positions[k as usize];
    rt.print_report(E_OK, line, stmt);
    })
}

/// Resume id of the first statement of the line GO TO x reaches; 0 past
/// the end of the program.
pub extern "C" fn rt_goto_target(r: RtP, x: f64) -> u32 {
    guard(r, move || {
    let rtm = rt(r);
    let v = match find_int2(x) {
        Ok(v) if v < 0xF000 => v,
        _ => {
            rtm.set_error(E_INT_RANGE);
            return 0;
        }
    };
    let i = rtm.line_numbers.partition_point(|&l| l < v);
    if i >= rtm.line_numbers.len() { 0 } else { rtm.line_first_id[i] }
    })
}

pub extern "C" fn rt_gosub(r: RtP, ret: u32) {
    guard(r, move || {
    let rt = rt(r);
    if rt.mem_used + rt.gosub.len() as u32 * 3 + 20 > rt.mem_avail {
        rt.set_error(E_OUT_OF_MEMORY);
        return;
    }
    rt.gosub.push(ret);
    })
}

pub extern "C" fn rt_return(r: RtP) -> u32 {
    guard(r, move || {
    let rt = rt(r);
    match rt.gosub.pop() {
        Some(v) => v,
        None => {
            rt.set_error(E_RETURN);
            0
        }
    }
    })
}

pub extern "C" fn rt_run(r: RtP, vars: *mut f64) {
    guard(r, move || {
    let rtm = rt(r);
    rtm.restore(0);
    let e = rtm.clear(0);
    clear_vars(rtm, vars);
    res(r, e);
    })
}

pub extern "C" fn rt_clear(r: RtP, vars: *mut f64, n: f64) {
    guard(r, move || {
    let rtm = rt(r);
    let n = match find_int2(n) {
        Ok(n) => n,
        Err(e) => return rtm.set_error(e),
    };
    let e = rtm.clear(n);
    clear_vars(rtm, vars);
    res(r, e);
    })
}

pub fn clear_vars(rt: &mut Rt, vars: *mut f64) {
    let n = rt.vars_len;
    for i in 0..n {
        unsafe { *vars.add(i) = f64::from_bits(UNDEF_BITS) };
    }
    for &(off, _) in &rt.label_slots {
        unsafe { *vars.add(off) = 0.0 };
    }
}

pub extern "C" fn rt_restore(r: RtP, x: f64) {
    guard(r, move || {
    let v = res(r, find_int2(x));
    rt(r).restore(v);
    })
}

pub extern "C" fn rt_randomize(r: RtP, x: f64) {
    guard(r, move || {
    let v = rt(r).randomize(x);
    res(r, v);
    })
}

pub extern "C" fn rt_rnd(r: RtP) -> f64 {
    guard(r, move || {
    rt(r).rnd()
    })
}

// ------------------------------------------------ numbers

pub extern "C" fn rt_fp_bin(r: RtP, o: u32, x: f64, y: f64) -> f64 {
    guard(r, move || {
    let v = if rt(r).exact { num::binary_exact(o, x, y) } else { num::binary(o, x, y) };
    res(r, v)
    })
}

/// Always the ROM's arithmetic (used by NEXT for fractional steps).
pub extern "C" fn rt_fp_exact(r: RtP, o: u32, x: f64, y: f64) -> f64 {
    guard(r, move || {
    res(r, num::binary_exact(o, x, y))
    })
}

pub extern "C" fn rt_fp_un(r: RtP, o: u32, x: f64) -> f64 {
    guard(r, move || {
    let v = if rt(r).exact { num::unary_exact(o, x) } else { num::unary(o, x) };
    res(r, v)
    })
}

pub extern "C" fn rt_peek(r: RtP, x: f64) -> f64 {
    guard(r, move || {
    match find_int2(x) {
        Ok(a) => rt(r).peek(a) as f64,
        Err(e) => {
            rt(r).set_error(e);
            0.0
        }
    }
    })
}

pub extern "C" fn rt_in(r: RtP, x: f64) -> f64 {
    guard(r, move || {
    match find_int2(x) {
        Ok(p) => rt(r).port_in(p) as f64,
        Err(e) => {
            rt(r).set_error(e);
            0.0
        }
    }
    })
}

pub extern "C" fn rt_poke(r: RtP, a: f64, v: f64) {
    guard(r, move || {
    let rtm = rt(r);
    let b = match two_param(v) {
        Ok(b) => b,
        Err(e) => return rtm.set_error(e),
    };
    match find_int2(a) {
        Ok(a) => rtm.poke(a, b),
        Err(e) => rtm.set_error(e),
    }
    })
}

pub extern "C" fn rt_out(r: RtP, p: f64, v: f64) {
    guard(r, move || {
    let rtm = rt(r);
    let b = match two_param(v) {
        Ok(b) => b,
        Err(e) => return rtm.set_error(e),
    };
    match find_int2(p) {
        Ok(p) => rtm.port_out(p, b),
        Err(e) => rtm.set_error(e),
    }
    })
}

/// TWO-PARAM's first value: magnitude 0..255, two's complemented if
/// negative.
fn two_param(v: f64) -> Result<u8, u8> {
    let (a, neg) = stk_to_a(v)?;
    Ok(if neg { a.wrapping_neg() } else { a })
}

pub extern "C" fn rt_point(r: RtP, x: f64, y: f64) -> f64 {
    guard(r, move || {
    let v = rt(r).scr.point(x, y);
    res(r, v)
    })
}

pub extern "C" fn rt_attr(r: RtP, y: f64, x: f64) -> f64 {
    guard(r, move || {
    let v = rt(r).scr.attr(y, x);
    res(r, v)
    })
}

// ------------------------------------------------ strings

pub extern "C" fn rt_s_lit(r: RtP, id: u32) {
    guard(r, move || {
    let rt = rt(r);
    let s = rt.lits[id as usize].clone();
    rt.spush(s);
    })
}

pub extern "C" fn rt_s_var(r: RtP, v: u32, kinds: *const u8, nk: u32, vals: *const f64) {
    guard(r, move || {
    let rtm = rt(r);
    let g = decode_subs(kinds, nk, vals);
    match rtm.str_ref(v as u8, &g) {
        Ok(s) => rtm.spush(s),
        Err(e) => rtm.set_error(e),
    }
    })
}

pub extern "C" fn rt_s_slice(r: RtP, kinds: *const u8, nk: u32, vals: *const f64) {
    guard(r, move || {
    let rtm = rt(r);
    let g = decode_subs(kinds, nk, vals);
    let mut s = rtm.spop();
    for gr in &g {
        match slice(&s, gr) {
            Ok(t) => s = t,
            Err(e) => return rtm.set_error(e),
        }
    }
    rtm.spush(s);
    })
}

pub extern "C" fn rt_s_assign(r: RtP, v: u32, kinds: *const u8, nk: u32, vals: *const f64) {
    guard(r, move || {
    let rtm = rt(r);
    let g = decode_subs(kinds, nk, vals);
    let s = rtm.spop();
    if let Err(e) = rtm.str_assign(v as u8, &g, s) {
        rtm.set_error(e);
    }
    })
}

pub extern "C" fn rt_s_concat(r: RtP) {
    guard(r, move || {
    let rt = rt(r);
    let b = rt.spop();
    let mut a = rt.spop();
    a.extend_from_slice(&b);
    rt.spush(a);
    })
}

pub extern "C" fn rt_s_and(r: RtP, y: f64) {
    guard(r, move || {
    let rt = rt(r);
    if y == 0.0 {
        rt.spop();
        rt.spush(Vec::new());
    }
    })
}

pub extern "C" fn rt_s_cmp(r: RtP, o: u32) -> f64 {
    guard(r, move || {
    let rt = rt(r);
    let b = rt.spop();
    let a = rt.spop();
    let op = match o {
        num::op::EQ => BinOp::Eq,
        num::op::NE => BinOp::Ne,
        num::op::LT => BinOp::Lt,
        num::op::GT => BinOp::Gt,
        num::op::LE => BinOp::Le,
        _ => BinOp::Ge,
    };
    crate::eval::str_cmp(op, &a, &b)
    })
}

pub extern "C" fn rt_s_len(r: RtP) -> f64 {
    guard(r, move || {
    rt(r).spop().len() as f64
    })
}

pub extern "C" fn rt_s_code(r: RtP) -> f64 {
    guard(r, move || {
    rt(r).spop().first().copied().unwrap_or(0) as f64
    })
}

pub extern "C" fn rt_s_val(r: RtP, vars: *mut f64) -> f64 {
    guard(r, move || {
    let rtm = rt(r);
    let s = rtm.spop();
    let v = Ev::new(rtm, vars).val(&s);
    res(r, v)
    })
}

pub extern "C" fn rt_s_vals(r: RtP, vars: *mut f64) {
    guard(r, move || {
    let rtm = rt(r);
    let s = rtm.spop();
    match Ev::new(rtm, vars).val_str(&s) {
        Ok(t) => rt(r).spush(t),
        Err(e) => rt(r).set_error(e),
    }
    })
}

pub extern "C" fn rt_s_usr(r: RtP) -> f64 {
    guard(r, move || {
    let rtm = rt(r);
    let s = rtm.spop();
    let v = crate::eval::usr_str(rtm, &s);
    res(r, v)
    })
}

pub extern "C" fn rt_s_str(r: RtP, x: f64) {
    guard(r, move || {
    rt(r).spush(num::to_text(x));
    })
}

pub extern "C" fn rt_s_chr(r: RtP, x: f64) {
    guard(r, move || {
    match find_int1(x) {
        Ok(c) => rt(r).spush(vec![c]),
        Err(e) => rt(r).set_error(e),
    }
    })
}

pub extern "C" fn rt_s_inkey(r: RtP) {
    guard(r, move || {
    let rt = rt(r);
    let s = rt.inkey();
    rt.spush(s);
    })
}

pub extern "C" fn rt_s_screen(r: RtP, y: f64, x: f64) {
    guard(r, move || {
    let rtm = rt(r);
    match rtm.scr.screen_s(y, x) {
        Ok(s) => rtm.spush(s),
        Err(e) => rtm.set_error(e),
    }
    })
}

pub extern "C" fn rt_s_drop(r: RtP) {
    guard(r, move || {
    rt(r).spop();
    })
}

// ------------------------------------------------ DEF FN

/// Enter a FN with `n` string arguments on the string stack.
pub extern "C" fn rt_fn_enter(r: RtP, n: u32) {
    guard(r, move || {
    let rt = rt(r);
    if rt.fn_depth > 200 {
        rt.set_error(E_OUT_OF_MEMORY);
        return;
    }
    rt.fn_depth += 1;
    let len = rt.sstack.len();
    let args: Vec<Vec<u8>> = rt.sstack.drain(len.saturating_sub(n as usize)..).collect();
    rt.fn_frames.push(rt.fn_sparams.len());
    rt.fn_sparams.extend(args);
    })
}

pub extern "C" fn rt_fn_leave(r: RtP) {
    guard(r, move || {
    let rt = rt(r);
    rt.fn_depth = rt.fn_depth.saturating_sub(1);
    if let Some(base) = rt.fn_frames.pop() {
        rt.fn_sparams.truncate(base);
    }
    })
}

pub extern "C" fn rt_s_param(r: RtP, j: u32) {
    guard(r, move || {
    let rt = rt(r);
    let base = rt.fn_frames.last().copied().unwrap_or(0);
    let s = rt.fn_sparams.get(base + j as usize).cloned().unwrap_or_default();
    rt.spush(s);
    })
}

// ------------------------------------------------ arrays

pub extern "C" fn rt_dim_num(r: RtP, v: u32, dims: *const f64, n: u32) {
    guard(r, move || {
    let d = unsafe { std::slice::from_raw_parts(dims, n as usize) };
    let e = rt(r).dim_num(v as u8, d);
    res(r, e)
    })
}

pub extern "C" fn rt_dim_str(r: RtP, v: u32, dims: *const f64, n: u32) {
    guard(r, move || {
    let d = unsafe { std::slice::from_raw_parts(dims, n as usize) };
    let e = rt(r).dim_str(v as u8, d);
    res(r, e)
    })
}

// ------------------------------------------------ READ

fn next_data(rt: &mut Rt, vars: *mut f64) -> Result<Val, u8> {
    if rt.data_ptr >= rt.data.len() {
        return Err(E_OUT_OF_DATA);
    }
    let item = rt.data[rt.data_ptr].expr.clone();
    rt.data_ptr += 1;
    let Some(e) = item else { return Err(E_NONSENSE) };
    Ev::new(rt, vars).value(&e)
}

pub extern "C" fn rt_read_num(r: RtP, vars: *mut f64) -> f64 {
    guard(r, move || {
    match next_data(rt(r), vars) {
        Ok(Val::N(v)) => v,
        Ok(Val::S(_)) => {
            rt(r).set_error(E_NONSENSE);
            0.0
        }
        Err(e) => {
            rt(r).set_error(e);
            0.0
        }
    }
    })
}

pub extern "C" fn rt_read_str(r: RtP, vars: *mut f64) {
    guard(r, move || {
    match next_data(rt(r), vars) {
        Ok(Val::S(s)) => rt(r).spush(s),
        Ok(Val::N(_)) => rt(r).set_error(E_NONSENSE),
        Err(e) => rt(r).set_error(e),
    }
    })
}

// ------------------------------------------------ PRINT

pub extern "C" fn rt_print_begin(r: RtP) {
    guard(r, move || {
    let rt = rt(r);
    if let Err(e) = rt.scr.chan_open(2) {
        rt.set_error(e);
    }
    rt.scr.temps();
    })
}

pub extern "C" fn rt_print_num(r: RtP, x: f64) {
    guard(r, move || {
    let rt = rt(r);
    rt.spend(64);
    let t = num::to_text(x);
    if let Err(e) = rt.scr.out_str(&t) {
        rt.set_error(e);
    }
    })
}

pub extern "C" fn rt_print_str(r: RtP) {
    guard(r, move || {
    let rt = rt(r);
    let s = rt.spop();
    rt.spend(8 + 8 * s.len() as i32);
    if let Err(e) = rt.scr.out_str(&s) {
        rt.set_error(e);
    }
    })
}

pub extern "C" fn rt_print_ctrl(r: RtP, c: u32) {
    guard(r, move || {
    let rt = rt(r);
    if let Err(e) = rt.scr.out(c as u8) {
        rt.set_error(e);
    }
    })
}

pub extern "C" fn rt_print_at(r: RtP, y: f64, x: f64) {
    guard(r, move || {
    let rtm = rt(r);
    // STK-TO-BC: the column (top) first, then the line
    let (col, _) = match stk_to_a(x) {
        Ok(v) => v,
        Err(e) => return rtm.set_error(e),
    };
    let (line, _) = match stk_to_a(y) {
        Ok(v) => v,
        Err(e) => return rtm.set_error(e),
    };
    let s = &mut rtm.scr;
    let r2 = s.out(0x16).and_then(|_| s.out(line)).and_then(|_| s.out(col));
    if let Err(e) = r2 {
        rtm.set_error(e);
    }
    })
}

pub extern "C" fn rt_print_tab(r: RtP, n: f64) {
    guard(r, move || {
    let rtm = rt(r);
    let v = match find_int2(n) {
        Ok(v) => v,
        Err(e) => return rtm.set_error(e),
    };
    let s = &mut rtm.scr;
    let r2 = s.out(0x17).and_then(|_| s.out(v as u8)).and_then(|_| s.out((v >> 8) as u8));
    if let Err(e) = r2 {
        rtm.set_error(e);
    }
    })
}

/// A colour item (0 INK .. 5 OVER) as a temporary colour.
pub extern "C" fn rt_colour_temp(r: RtP, which: u32, n: f64) {
    guard(r, move || {
    let rtm = rt(r);
    let d = match find_int1(n) {
        Ok(d) => d,
        Err(e) => return rtm.set_error(e),
    };
    if let Err(e) = rtm.scr.co_temp_5(0x10 + which as u8, d) {
        rtm.set_error(e);
    }
    })
}

pub extern "C" fn rt_print_stream(r: RtP, n: f64) {
    guard(r, move || {
    let rtm = rt(r);
    let v = match find_int1(n) {
        Ok(v) => v,
        Err(e) => return rtm.set_error(e),
    };
    if v >= 0x10 {
        return rtm.set_error(crate::screen::E_STREAM);
    }
    if let Err(e) = rtm.scr.chan_open(v) {
        rtm.set_error(e);
    }
    })
}

/// INK n etc. as statements (CLASS-07).
pub extern "C" fn rt_colour_stmt(r: RtP, which: u32, n: f64) {
    guard(r, move || {
    let rtm = rt(r);
    rtm.scr.mem.set_bit(crate::screen::TV_FLAG, 0, false);
    rtm.scr.temps();
    rt_colour_temp(r, which, n);
    if rtm.h.err != 0 {
        return;
    }
    rtm.scr.temps_to_perm();
    })
}

pub extern "C" fn rt_border(r: RtP, n: f64) {
    guard(r, move || {
    let rtm = rt(r);
    let v = match find_int1(n) {
        Ok(v) if v < 8 => v,
        Ok(_) => return rtm.set_error(crate::screen::E_COLOUR),
        Err(e) => return rtm.set_error(e),
    };
    rtm.machine().set_border(v);
    let mut a = v << 3;
    if a & 0x20 == 0 {
        a ^= 7;
    }
    rtm.scr.mem.w(BORDCR, a);
    })
}

pub extern "C" fn rt_cls(r: RtP) {
    guard(r, move || {
    rt(r).spend(512);
    rt(r).scr.cls();
    })
}

// ------------------------------------------------ graphics

pub extern "C" fn rt_class09(r: RtP) {
    guard(r, move || {
    rt(r).scr.class_09();
    })
}

pub extern "C" fn rt_plot(r: RtP, x: f64, y: f64) {
    guard(r, move || {
    rt(r).spend(8);
    let e = rt(r).scr.plot(x, y);
    res(r, e)
    })
}

pub extern "C" fn rt_draw(r: RtP, x: f64, y: f64) {
    guard(r, move || {
    rt(r).spend(64);
    let e = rt(r).scr.draw(x, y);
    res(r, e)
    })
}

pub extern "C" fn rt_draw_arc(r: RtP, x: f64, y: f64, a: f64) {
    guard(r, move || {
    rt(r).spend(512);
    let e = rt(r).scr.draw_arc(x, y, a);
    res(r, e)
    })
}

pub extern "C" fn rt_circle(r: RtP, x: f64, y: f64, z: f64) {
    guard(r, move || {
    rt(r).spend(512);
    let e = rt(r).scr.circle(x, y, z);
    res(r, e)
    })
}

// ------------------------------------------------ sound and waits

pub extern "C" fn rt_beep(r: RtP, d: f64, p: f64) {
    guard(r, move || {
    let rtm = rt(r);
    if let Err(e) = rtm.beep(d, p) {
        rtm.set_error(e);
    }
    })
}

/// 1 while more than a frame of sound is still queued; 3 BREAK.
pub extern "C" fn rt_beep_wait(r: RtP) -> u32 {
    guard(r, move || {
    let rt = rt(r);
    if rt.break_pressed() {
        return 3;
    }
    if rt.machine_ref().beep_pending() > 0.021 { 1 } else { 0 }
    })
}

pub extern "C" fn rt_pause_start(r: RtP, n: f64) {
    guard(r, move || {
    let rtm = rt(r);
    match find_int2(n) {
        Ok(v) => rtm.wait = Wait::Pause(v as u32),
        Err(e) => rtm.set_error(e),
    }
    })
}

/// Called once per frame after the interrupt: 1 still pausing, 0 done.
pub extern "C" fn rt_pause_poll(r: RtP) -> u32 {
    guard(r, move || {
    let rt = rt(r);
    let Wait::Pause(n) = rt.wait else { return 0 };
    let n = if n == 0 { 0xFFFF } else { n - 1 };
    let mut done = n == 0;
    let n = if n == 0xFFFF { 0 } else { n };
    if !done && rt.m().bit(FLAGS, 5) {
        done = true;
    }
    if done {
        rt.mem().set_bit(FLAGS, 5, false);
        rt.wait = Wait::None;
        if rt.break_pressed() { 3 } else { 0 }
    } else {
        rt.wait = Wait::Pause(n);
        1
    }
    })
}

// ------------------------------------------------ INPUT

pub extern "C" fn rt_input_begin(r: RtP) {
    guard(r, move || {
    let rtm = rt(r);
    if let Err(e) = rtm.input_begin() {
        rtm.set_error(e);
    }
    })
}

/// Start editing a value: kind 0 number, 1 string, 2 LINE.
pub extern "C" fn rt_input_start(r: RtP, kind: u32) {
    guard(r, move || {
    let rtm = rt(r);
    if let Err(e) = rtm.input_start(kind) {
        rtm.set_error(e);
    }
    })
}

/// 1 still editing (wait for the next frame), 0 done.
pub extern "C" fn rt_input_poll(r: RtP, vars: *mut f64) -> u32 {
    guard(r, move || {
    let rtm = rt(r);
    match rtm.input_poll(vars) {
        Ok(v) => v,
        Err(e) => {
            rtm.set_error(e);
            0
        }
    }
    })
}

pub extern "C" fn rt_input_target_num(r: RtP, slot: u32) {
    guard(r, move || {
    rt(r).input_target = Some(crate::input::Target::Num(slot as usize));
    })
}

pub extern "C" fn rt_input_target_arr(r: RtP, a: u32, subs: *const f64, n: u32) {
    guard(r, move || {
    let rtm = rt(r);
    let s = unsafe { std::slice::from_raw_parts(subs, n as usize) };
    match rtm.num_index(a as u8, s) {
        Ok(i) => rtm.input_target = Some(crate::input::Target::Arr(a as u8, i)),
        Err(e) => rtm.set_error(e),
    }
    })
}

pub extern "C" fn rt_input_target_str(r: RtP, v: u32, kinds: *const u8, nk: u32, vals: *const f64) {
    guard(r, move || {
    let g = decode_subs(kinds, nk, vals);
    rt(r).input_target = Some(crate::input::Target::Str(v as u8, g));
    })
}

pub extern "C" fn rt_input_end(r: RtP) {
    guard(r, move || {
    rt(r).input_end();
    })
}

