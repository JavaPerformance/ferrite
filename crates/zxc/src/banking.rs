//! 128K banking (M8): compiled functions and variables in RAM banks 0, 1,
//! 3, 4, 6 and 7, paged in at $C000-$FFFF; far calls through stubs in
//! main memory and a trampoline; the bank sections of the assembler
//! source (z80-asm `BANK n`), which zx-pack loads into their banks from
//! the tape; the start-up check; the bank map of the build output.
//!
//! See docs/compilers/DESIGN.md, "128K banking (M8)", for the rules. In
//! short:
//!
//! * A banked function `f` (symbol `_f`) is assembled in its bank as
//!   `_f__b`; `_f` itself is a 7-byte stub in main memory (`push hl / ld
//!   hl,_f__b / jp __zxc_farN`), so every caller, function pointer and
//!   hand-written routine reaches it from anywhere. Calls between
//!   functions of the same bank are plain `call _g__b`.
//! * The trampoline keeps every register (arguments in, results and flags
//!   out), so the callers' register allocation (IPRA) holds. It writes the
//!   paging shadow first and then the port: `BANKM` ($5B5C, the 128K
//!   ROM's) in the `rom` profile, the Kit's `bank_port` and `page_out`
//!   in the `kit` profile, so an interrupt that pages and restores from
//!   the shadow leaves the port as the shadow says. The caller's bank
//!   goes back on return (`__zxc_rets`, one entry a bank), so calls nest
//!   and recurse across banks on the CPU stack.
//! * Not banked: STDCALL and FASTCALL functions (the callee pops),
//!   Float arguments, and everything an interrupt handler reaches (the
//!   trampoline is not re-entrant, and an interrupt comes with any bank
//!   paged in). Stack arguments of the default convention (more than
//!   three) are read 2 bytes further up, past the trampoline's return
//!   entry, and such a function is always called through its stub, even
//!   from its own bank (M8.1).
//! * Banked data (`__bank(n)` on a variable) is seen only by code of the
//!   same bank: naming it anywhere else is an error. A pointer to it is
//!   valid only while its bank is paged in, so only in that bank's code.
//! * Main memory ends at $BFFF in a banked build.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;

use zxc_ir::{CallConv, Module, Ty};
use zxc_z80::{Event, Item, Output};

use crate::Origin;

/// Bytes a bank holds at $C000.
pub const BANK_SIZE: u32 = 16384;
/// Every bank section starts with `$5A, n` (checked at start-up).
pub const MARKER: u32 = 2;
/// Bytes of a far-call stub in main memory.
pub const STUB_BYTES: u32 = 7;
/// The banks automatic placement uses unless told otherwise.
pub const DEFAULT_BANKS: [u8; 4] = [1, 3, 4, 6];
/// The 128K ROM's copy of the last value written to $7FFD.
pub const BANKM: u16 = 0x5B5C;
/// Where main memory ends in a banked build (the bank is at $C000).
pub const MAIN_END: u32 = 0xC000;

/// How a build places code in 128K banks (`[compile] banks`).
#[derive(Clone, Debug, Default)]
pub struct BankOptions {
    /// `banks = "auto"`: when the program does not fit main memory,
    /// functions go into banks by themselves.
    pub auto: bool,
    /// The banks automatic placement may use, in order (empty: 1, 3, 4,
    /// 6). Banks 0 and 7 only when named: under the Kit, bank 7 holds the
    /// second screen and the mirror.
    pub banks: Vec<u8>,
    /// A placement decided already (the second build of `auto`).
    pub fixed: Option<Plan>,
}

/// Where every function and variable goes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Banked functions (IR name -> bank).
    pub functions: HashMap<String, u8>,
    /// Banked variables (IR name -> bank).
    pub globals: HashMap<String, u8>,
    /// Placed by `auto` (the bank map says so).
    pub auto: Vec<String>,
    /// Kept in main memory by `auto` although they could be banked, with
    /// the reason (M8.1: they reach hand-written code; the bank map
    /// lists them).
    pub kept: Vec<(String, String)>,
}

impl Plan {
    /// The banks used, in order.
    pub fn banks(&self) -> Vec<u8> {
        let mut b: Vec<u8> = self.functions.values().chain(self.globals.values()).copied().collect();
        b.sort();
        b.dedup();
        b
    }
}

/// Which function (module index) or global each backend line belongs to.
pub struct Owners {
    pub code: Vec<Option<usize>>,
    pub data: Vec<Option<usize>>,
    pub bss: Vec<Option<usize>>,
}

pub fn owners(m: &Module, out: &Output) -> Owners {
    let mut code = vec![None; out.code.len()];
    let mut pending: Vec<usize> = Vec::new();
    let mut cur: Option<usize> = None;
    for (i, l) in out.code.iter().enumerate() {
        for e in &l.events {
            if let Event::FuncStart(k) = e {
                cur = Some(*k);
                for p in pending.drain(..) {
                    code[p] = Some(*k);
                }
            }
        }
        match cur {
            Some(k) => code[i] = Some(k),
            None => pending.push(i),
        }
        if l.events.iter().any(|e| matches!(e, Event::FuncEnd(_))) {
            cur = None;
        }
    }
    let globals = |lines: &[zxc_z80::AsmLine]| {
        let by_symbol: HashMap<&str, usize> = m.globals.iter().enumerate().map(|(i, g)| (g.symbol.as_str(), i)).collect();
        let mut own = vec![None; lines.len()];
        let mut start: Option<usize> = None;
        let mut owner: Option<usize> = None;
        let close = |own: &mut Vec<Option<usize>>, from: Option<usize>, to: usize, who: Option<usize>| {
            if let (Some(f), Some(w)) = (from, who) {
                for o in &mut own[f..to] {
                    *o = Some(w);
                }
            }
        };
        for (i, l) in lines.iter().enumerate() {
            match &l.item {
                Item::Comment(_) => {
                    close(&mut own, start, i, owner);
                    start = Some(i);
                    owner = None;
                }
                Item::Label(s) if start.is_some() && owner.is_none() => owner = by_symbol.get(s.as_str()).copied(),
                _ => {}
            }
        }
        close(&mut own, start, lines.len(), owner);
        own
    };
    Owners { code, data: globals(&out.data), bss: globals(&out.bss) }
}

/// Bytes of each function's code (the backend's sizes, which are the
/// assembler's; a line of inline assembler counts 4).
pub fn function_sizes(m: &Module, out: &Output, own: &Owners) -> Vec<u32> {
    let mut s = vec![0u32; m.functions.len()];
    for (l, o) in out.code.iter().zip(&own.code) {
        if let Some(k) = o {
            s[*k] += match &l.item {
                Item::Inst(i) => i.cost().bytes as u32,
                Item::Asm(t) if !t.trim().is_empty() && !t.trim_start().starts_with(';') => 4,
                _ => 0,
            };
        }
    }
    s
}

fn global_bytes(g: &zxc_ir::Global) -> u32 {
    g.size as u32 + if g.align > 1 { g.align as u32 - 1 } else { 0 }
}

/// Functions an interrupt handler reaches (with indirect calls: every
/// address-taken function).
pub fn interrupt_reach(m: &Module) -> Vec<bool> {
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let n = m.functions.len();
    let mut seen = vec![false; n];
    let mut work: Vec<usize> = (0..n).filter(|&i| m.functions[i].attrs.interrupt).collect();
    while let Some(k) = work.pop() {
        if seen[k] {
            continue;
        }
        seen[k] = true;
        work.extend(cg.callees[k].iter().copied());
        if cg.has_indirect[k] {
            work.extend((0..n).filter(|&j| cg.address_taken[j]));
        }
    }
    seen
}

/// Why function `i` cannot be in a bank (`None`: it can).
pub fn not_bankable(m: &Module, i: usize, irq: &[bool]) -> Option<String> {
    let f = &m.functions[i];
    if irq[i] {
        return Some(if f.attrs.interrupt {
            "it is an interrupt handler (an interrupt comes with any bank paged in)".into()
        } else {
            "an interrupt handler calls it (an interrupt comes with any bank paged in, and the far-call trampoline is not re-entrant)".into()
        });
    }
    if f.attrs.conv != CallConv::Default {
        return Some(format!("it is {} (its arguments are on the stack, and a far call puts the trampoline's return address between)", f.attrs.conv.name().to_uppercase()));
    }
    if f.params.contains(&Ty::F40) {
        return Some("it takes a Float argument (passed on the stack)".into());
    }
    // Other stack arguments (more than three, or 32-bit ones past the
    // first two slots) are fine since M8.1: the function reads them 2
    // bytes further up (`far_entry`), past the trampoline's return entry.
    None
}

/// Does function `i` take arguments on the stack (default convention)?
fn stack_args(m: &Module, i: usize) -> bool {
    let f = &m.functions[i];
    let ws: Vec<zxc_contract::Width> = f
        .params
        .iter()
        .map(|t| match t {
            Ty::I1 | Ty::I8 => zxc_contract::Width::W8,
            Ty::I16 | Ty::Ptr => zxc_contract::Width::W16,
            _ => zxc_contract::Width::W32,
        })
        .collect();
    f.attrs.conv == CallConv::Default && zxc_contract::default_arg_locs(&ws).contains(&zxc_contract::Loc::Stack)
}

/// Banked functions with stack arguments (M8.1), for the backend: the
/// far-call trampoline leaves its return entry above the caller's return
/// address, so they find their arguments 2 bytes further up. Every call
/// of them goes through the stub, even from their own bank (`emit_banks`).
/// `fixed`: the placement decided (`auto`); else `__bank(n)`.
pub fn far_entry(m: &Module, fixed: Option<&Plan>) -> Vec<String> {
    (0..m.functions.len())
        .filter(|&i| {
            let f = &m.functions[i];
            let banked = match fixed {
                Some(p) => p.functions.contains_key(&f.name),
                None => parse_bank(&f.attrs.section).is_some(),
            };
            banked && stack_args(m, i)
        })
        .map(|i| m.functions[i].name.clone())
        .collect()
}

fn parse_bank(section: &str) -> Option<u8> {
    section.strip_prefix("bank").and_then(|n| n.parse().ok())
}

/// The placement the program asks for (`__bank(n)`, `#pragma zxc_bank`),
/// checked; `None` when nothing is banked (the build is then exactly the
/// unbanked one).
pub fn explicit_plan(m: &Module) -> Result<Option<Plan>, Vec<String>> {
    let mut p = Plan::default();
    let mut errors = Vec::new();
    let irq = if m.functions.iter().any(|f| parse_bank(&f.attrs.section).is_some()) { interrupt_reach(m) } else { Vec::new() };
    for (i, f) in m.functions.iter().enumerate() {
        if let Some(b) = parse_bank(&f.attrs.section) {
            if let Some(why) = not_bankable(m, i, &irq) {
                errors.push(format!("{} cannot go into bank {b}: {why}; keep it in main memory", f.name));
                continue;
            }
            p.functions.insert(f.name.clone(), b);
        }
    }
    for (n, b) in &m.data_banks {
        if m.global(n).is_some_and(|g| !g.external) {
            p.globals.insert(n.clone(), *b);
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok((!p.functions.is_empty() || !p.globals.is_empty()).then_some(p))
}

/// A bank's contents: (bank, bytes, [(name, bytes)]).
type Contents = (u8, u32, Vec<(String, u32)>);

/// What is in each bank by size.
fn contents(m: &Module, p: &Plan, sizes: &[u32]) -> Vec<Contents> {
    let mut by: Vec<Contents> = Vec::new();
    let mut add = |b: u8, name: &str, n: u32| {
        let i = match by.iter().position(|x| x.0 == b) {
            Some(i) => i,
            None => {
                by.push((b, MARKER, Vec::new()));
                by.len() - 1
            }
        };
        by[i].1 += n;
        by[i].2.push((name.to_string(), n));
    };
    for (i, f) in m.functions.iter().enumerate() {
        if let Some(&b) = p.functions.get(&f.name) {
            add(b, &f.name, sizes[i]);
        }
    }
    for g in &m.globals {
        if let Some(&b) = p.globals.get(&g.name) {
            add(b, &g.name, global_bytes(g));
        }
    }
    by.sort_by_key(|x| x.0);
    by
}

/// Errors for functions bigger than a bank and banks that overflow.
pub fn check_sizes(m: &Module, p: &Plan, sizes: &[u32]) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    for (i, f) in m.functions.iter().enumerate() {
        if p.functions.contains_key(&f.name) && sizes[i] > BANK_SIZE - MARKER {
            errors.push(format!(
                "{} is {} bytes of code, more than a bank holds ({} bytes at $C000-$FFFF): split it into smaller functions",
                f.name,
                sizes[i],
                BANK_SIZE - MARKER
            ));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    for (b, used, mut what) in contents(m, p, sizes) {
        if used > BANK_SIZE {
            what.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let big: Vec<String> = what.iter().take(5).map(|(n, s)| format!("{n} {s}")).collect();
            errors.push(format!(
                "bank {b} is full: its code and data are {used} bytes, {} more than the {BANK_SIZE} a bank holds (the biggest: {}); move some to another bank",
                used - BANK_SIZE,
                big.join(", ")
            ));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// Automatic placement, first step: every function that may go into a
/// bank and is not placed yet (all but `main` and what an interrupt
/// reaches), packed into `banks` in source order (neighbours call each
/// other), first fit.
pub fn auto_all(m: &Module, out: &Output, start: Option<&Plan>, banks: &[u8], hand: &Hand) -> Result<Plan, Vec<String>> {
    let own = owners(m, out);
    let sizes = function_sizes(m, out, &own);
    let irq = interrupt_reach(m);
    let mut p = start.cloned().unwrap_or_default();
    let banks: Vec<u8> = if banks.is_empty() { DEFAULT_BANKS.to_vec() } else { banks.to_vec() };
    let mut used: HashMap<u8, u32> = contents(m, &p, &sizes).into_iter().map(|(b, n, _)| (b, n)).collect();
    let mut errors = Vec::new();
    let mut cur = 0usize;
    let refuse = auto_refusals(m, hand);
    for (i, f) in m.functions.iter().enumerate() {
        if f.name == "main" || p.functions.contains_key(&f.name) || not_bankable(m, i, &irq).is_some() {
            continue;
        }
        if let Some(why) = &refuse[i] {
            p.kept.push((f.name.clone(), why.clone()));
            continue;
        }
        let need = sizes[i];
        if need > BANK_SIZE - MARKER {
            errors.push(format!(
                "{} is {need} bytes of code, more than a bank holds ({} bytes at $C000-$FFFF): split it into smaller functions",
                f.name,
                BANK_SIZE - MARKER
            ));
            continue;
        }
        // First fit, starting at the bank the previous function went to.
        let fit = (0..banks.len()).map(|k| (cur + k) % banks.len()).find(|&k| used.get(&banks[k]).copied().unwrap_or(MARKER) + need <= BANK_SIZE);
        match fit {
            Some(k) => {
                cur = k;
                *used.entry(banks[k]).or_insert(MARKER) += need;
                p.functions.insert(f.name.clone(), banks[k]);
                p.auto.push(f.name.clone());
            }
            None => {
                let list: Vec<String> = banks.iter().map(|b| b.to_string()).collect();
                errors.push(format!(
                    "the program's code does not fit: {} ({need} bytes) has no room in banks {} or main memory; make it smaller ([compile] opt = \"size\")",
                    f.name,
                    list.join(", ")
                ));
                break;
            }
        }
    }
    if errors.is_empty() { Ok(p) } else { Err(errors) }
}

/// Automatic placement, second step: with `free` bytes left in main
/// memory after the first step, functions come back into main memory,
/// those nearest `main` in the call graph first (`main`'s callees, then
/// theirs), while they fit (each one saves its stub).
pub fn auto_refine(m: &Module, out: &Output, p: &Plan, free: i64) -> Plan {
    let own = owners(m, out);
    let sizes = function_sizes(m, out, &own);
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let mut order = Vec::new();
    let mut seen = vec![false; m.functions.len()];
    let mut q: VecDeque<usize> = m.functions.iter().position(|f| f.name == "main").into_iter().collect();
    while let Some(k) = q.pop_front() {
        if std::mem::replace(&mut seen[k], true) {
            continue;
        }
        order.push(k);
        q.extend(cg.callees[k].iter().copied().filter(|&c| !seen[c]));
    }
    order.extend((0..m.functions.len()).filter(|&k| !seen[k]));
    let auto: HashSet<&str> = p.auto.iter().map(|s| s.as_str()).collect();
    let mut out_p = p.clone();
    let mut free = free;
    for k in order {
        let f = &m.functions[k];
        if !auto.contains(f.name.as_str()) {
            continue;
        }
        let cost = sizes[k] as i64 - STUB_BYTES as i64;
        if cost <= free {
            free -= cost;
            out_p.functions.remove(&f.name);
            out_p.auto.retain(|n| *n != f.name);
        }
    }
    out_p
}

/// Hand-written routines (externs with no C body; not zxc's runtime) a
/// function reaches by direct calls through compiled functions, and
/// whether it calls through a function pointer: per function, the first
/// routine found and the function that calls it.
fn asm_reach(
    m: &Module,
    cg: &zxc_ir::passes::callgraph::CallGraph,
    stop: &dyn Fn(usize) -> bool,
    safe: &HashSet<String>,
) -> Vec<Option<(String, String)>> {
    let n = m.functions.len();
    // (M10b: not the routines known never to page or use $C000-$FFFF.)
    let hand = |e: &str| m.function(e).is_none() && !e.starts_with("__zxc_") && !safe.contains(m.extern_(e).map_or(e, |x| x.symbol.as_str()));
    let mut reach: Vec<Option<(String, String)>> = (0..n)
        .map(|i| cg.extern_callees[i].iter().find(|e| hand(e)).map(|e| (e.clone(), m.functions[i].name.clone())))
        .collect();
    loop {
        let mut changed = false;
        for i in 0..n {
            if reach[i].is_some() {
                continue;
            }
            if let Some(&k) = cg.callees[i].iter().find(|&&k| !stop(k) && reach[k].is_some()) {
                reach[i] = reach[k].clone();
                changed = true;
            }
        }
        if !changed {
            return reach;
        }
    }
}

/// Why automatic placement keeps function `i` in main memory although it
/// could be banked (M8.1; `None`: it may go into a bank). A function that
/// reaches hand-written code, directly or through compiled functions, or
/// calls through a function pointer stays: that code may page $C000
/// itself (the Kit's double buffer pages bank 7 there, Sprites 2 bank 0)
/// or expect a bank there (the back screen, sprite data, glyph planes,
/// the mirror), and in a bank it would run with its own bank at $C000
/// instead (Glimmerwood 2 with `banks = [1]` crashed in spr2_blit).
/// `__bank(n)` places such a function anyway.
pub fn auto_refusals(m: &Module, hand: &Hand) -> Vec<Option<String>> {
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let reach = asm_reach(m, &cg, &|_| false, &hand.safe);
    let paged = paged_callees(m, &cg);
    let given = callbacks_using_pointers(m, &cg, hand);
    (0..m.functions.len())
        .map(|i| {
            if let Some((g, r)) = &paged[i] {
                Some(format!("it is called from {g}, which pages $C000 ({r}): it may expect that bank there"))
            } else if let Some((r, via)) = &reach[i] {
                let r = m.extern_(r).map_or(r.as_str(), |e| e.symbol.as_str());
                let via = if *via == m.functions[i].name { String::new() } else { format!(" through {via}") };
                Some(format!("it calls hand-written {r}{via}, which may page $C000 or expect a bank there"))
            } else if cg.has_indirect[i] {
                Some("it calls through a function pointer (what it reaches may page $C000 or expect a bank there)".into())
            } else if let Some(how) = &given[i] {
                Some(format!("{how} and uses memory through a pointer: one its caller gives may be at $C000-$FFFF (the back screen, sprite data), where its bank would be"))
            } else {
                None
            }
        })
        .collect()
}

/// Functions called, directly or through compiled functions, from a
/// function that calls a routine of `PAGES_C000` (they may run while it
/// has another bank at $C000, and expect it there): the caller and the
/// routine.
fn paged_callees(m: &Module, cg: &zxc_ir::passes::callgraph::CallGraph) -> Vec<Option<(String, String)>> {
    let n = m.functions.len();
    let mut out: Vec<Option<(String, String)>> = vec![None; n];
    for g in 0..n {
        let Some(r) = cg.extern_callees[g].iter().find_map(|e| m.extern_(e).filter(|x| m.function(e).is_none() && PAGES_C000.contains(&x.symbol.as_str())))
        else {
            continue;
        };
        let mut work: Vec<usize> = cg.callees[g].clone();
        while let Some(k) = work.pop() {
            if out[k].is_some() || k == g {
                continue;
            }
            out[k] = Some((m.functions[g].name.clone(), r.symbol.clone()));
            work.extend(cg.callees[k].iter().copied());
        }
    }
    out
}

/// Explicitly banked functions called from a function that pages $C000
/// (`PAGES_C000`) and reaching hand-written code: they run with their own
/// bank there, so a Kit routine that draws into the back screen or reads
/// sprite data at $C000 would use the wrong bank. Warnings (M8.1; the
/// order of the calls is not followed).
pub fn paged_caller_warnings(m: &Module, p: &Plan, safe: &HashSet<String>) -> Vec<String> {
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let reach = asm_reach(m, &cg, &|_| false, safe);
    let paged = paged_callees(m, &cg);
    let mut w = Vec::new();
    for (i, f) in m.functions.iter().enumerate() {
        let (Some(b), Some((g, r)), Some((h, _))) = (p.functions.get(&f.name), &paged[i], &reach[i]) else { continue };
        if p.auto.contains(&f.name) {
            continue;
        }
        let h = m.extern_(h).map_or(h.as_str(), |e| e.symbol.as_str());
        w.push(format!(
            "warning: {} (bank {b}) is called from {g}, which pages $C000 ({r}), and calls hand-written {h}: it runs with bank {b} at $C000, \
             so a routine that draws into the back screen or reads data there uses bank {b} instead. Keep {} in main memory if it does",
            f.name, f.name
        ));
    }
    w
}

/// Kit routines that return with another bank at $C000 (the back
/// screen's bank 7, bank 0, or the one asked for).
pub const PAGES_C000: [&str; 4] = ["page_c000", "db_begin", "db_end", "db_other"];

/// Kit profile: a banked function that calls a routine of `PAGES_C000`,
/// directly or through functions in main memory, would return into
/// whatever that routine left at $C000, not its own code: an error
/// (M8.1). (Calls into other banked functions come back through the
/// trampoline, which pages the caller's bank again.)
pub fn check_paging_calls(m: &Module, p: &Plan) -> Result<(), Vec<String>> {
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let banked = |k: usize| p.functions.contains_key(&m.functions[k].name);
    let n = m.functions.len();
    let pages = |e: &str| m.extern_(e).is_some_and(|x| PAGES_C000.contains(&x.symbol.as_str())) && m.function(e).is_none();
    let mut reach: Vec<Option<(String, String)>> =
        (0..n).map(|i| cg.extern_callees[i].iter().find(|e| pages(e)).map(|e| (e.clone(), m.functions[i].name.clone()))).collect();
    loop {
        let mut changed = false;
        for i in 0..n {
            if reach[i].is_none()
                && let Some(&k) = cg.callees[i].iter().find(|&&k| !banked(k) && reach[k].is_some())
            {
                reach[i] = reach[k].clone();
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut errors = Vec::new();
    for (i, f) in m.functions.iter().enumerate() {
        let Some(&b) = p.functions.get(&f.name) else { continue };
        if let Some((r, via)) = &reach[i] {
            let r = m.extern_(r).map_or(r.as_str(), |e| e.symbol.as_str());
            let via = if *via == f.name { String::new() } else { format!(" (through {via}, in main memory)") };
            errors.push(format!(
                "{} (in bank {b}) calls {r}{via}, which returns with another bank paged in at $C000: {} would return into that bank, not its code. \
                 Call {r} from main memory (keep {} out of the bank)",
                f.name, f.name, f.name
            ));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// Variables holding the address of banked data (a pointer table, a
/// struct field) read by code outside that bank: warnings (M8.1). The
/// names of banked variables are checked by `check_data_refs`; this is
/// the hole it left: Glimmerwood 2's `level_name[]` in main memory, with
/// the addresses of bank-1 strings, read in main memory, printed garbage.
pub fn data_pointer_warnings(m: &Module, out: &Output, own: &Owners, p: &Plan) -> Vec<String> {
    if p.globals.is_empty() {
        return Vec::new();
    }
    let bank_of = |name: &str| -> Option<(&str, u8)> {
        let g = m.globals.iter().find(|g| g.name == name || g.symbol == name)?;
        p.globals.get(&g.name).map(|b| (g.name.as_str(), *b))
    };
    // Who names each global's symbol (after inlining).
    let mut users: HashMap<&str, Vec<usize>> = HashMap::new();
    for (l, o) in out.code.iter().zip(&own.code) {
        let Some(k) = o else { continue };
        for id in crate::identifiers(&l.text()) {
            if let Some(g) = m.globals.iter().find(|g| g.symbol == id) {
                let u = users.entry(g.name.as_str()).or_default();
                if !u.contains(k) {
                    u.push(*k);
                }
            }
        }
    }
    let mut warnings = Vec::new();
    for g in &m.globals {
        let here = p.globals.get(&g.name).copied();
        let mut told = false;
        for it in g.init.iter().flatten() {
            let zxc_ir::Init::Addr(s, _) = it else { continue };
            let Some((target, b)) = bank_of(s) else { continue };
            if here == Some(b) || told {
                continue;
            }
            let readers: Vec<&str> = users
                .get(g.name.as_str())
                .into_iter()
                .flatten()
                .filter(|&&k| p.functions.get(&m.functions[k].name) != Some(&b))
                .map(|&k| m.functions[k].name.as_str())
                .collect();
            if readers.is_empty() {
                continue;
            }
            told = true;
            let wher = match here {
                Some(h) => format!("in bank {h}"),
                None => "in main memory".into(),
            };
            let more = if readers.len() > 3 { format!(" and {} more", readers.len() - 3) } else { String::new() };
            warnings.push(format!(
                "warning: {} ({wher}) holds the address of {target}, which is in bank {b}, and {}{more} outside bank {b} read{} it: \
                 what it points to is there only while bank {b} is paged in (in bank {b}'s code). Put {} in bank {b} too, or {target} in main memory",
                g.name,
                readers.iter().take(3).copied().collect::<Vec<_>>().join(", "),
                if readers.len() == 1 { "s" } else { "" },
                g.name
            ));
        }
    }
    warnings
}

/// Names of banked variables used by code outside their bank: errors.
pub fn check_data_refs(m: &Module, out: &Output, own: &Owners, p: &Plan) -> Result<(), Vec<String>> {
    if p.globals.is_empty() {
        return Ok(());
    }
    let by_symbol: HashMap<&str, (&str, u8)> =
        m.globals.iter().filter_map(|g| p.globals.get(&g.name).map(|b| (g.symbol.as_str(), (g.name.as_str(), *b)))).collect();
    let mut errors = Vec::new();
    let mut told: HashSet<(usize, &str)> = HashSet::new();
    for (l, o) in out.code.iter().zip(&own.code) {
        let Some(k) = o else { continue };
        let f = &m.functions[*k];
        let here = p.functions.get(&f.name).copied();
        for id in crate::identifiers(&l.text()) {
            if let Some((g, b)) = by_symbol.get(id.as_str())
                && here != Some(*b)
                && told.insert((*k, g))
            {
                let wher = match here {
                    Some(h) => format!("in bank {h}"),
                    None => "in main memory".into(),
                };
                let fix = if f.name == "main" {
                    format!("Move what uses {g} into a function in bank {b}, or put {g} in main memory")
                } else {
                    format!("Put {} in bank {b} too, or {g} in main memory", f.name)
                };
                errors.push(format!(
                    "{} ({wher}) uses {g}, which is in bank {b}: only code in bank {b} sees it (a banked variable is at $C000-$FFFF only while its bank is paged in). {fix}",
                    f.name
                ));
            }
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// One instruction or label line of a banked function, as it goes into
/// its bank: its own label is `_f__b`, calls and jumps to functions of
/// the same bank go straight to theirs.
fn bank_line(text: &str, own_symbol: &str, same_bank: &HashSet<&str>) -> String {
    if text.strip_suffix(':') == Some(own_symbol) {
        return format!("{own_symbol}__b:");
    }
    let t = text.trim_start();
    let (mn, ops) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    if !(mn.eq_ignore_ascii_case("call") || mn.eq_ignore_ascii_case("jp")) {
        return text.to_string();
    }
    let ops = ops.trim();
    let (pre, target) = match ops.rsplit_once(',') {
        Some((c, t)) => (format!("{c},"), t.trim()),
        None => (String::new(), ops),
    };
    if same_bank.contains(target) {
        format!("        {mn} {pre}{target}__b")
    } else {
        text.to_string()
    }
}

/// The paging shadow and how the port is written.
struct Paging {
    /// The shadow variable.
    shadow: &'static str,
    /// Write A (the new shadow value) to the port; BC kept.
    out_keep_bc: &'static str,
    /// Write A to the port; BC free.
    out_free_bc: &'static str,
}

fn paging(kit: bool) -> Paging {
    if kit {
        Paging {
            shadow: "bank_port",
            out_keep_bc: "        call page_out           ; the port from bank_port and bank_scr\n",
            out_free_bc: "        call page_out\n",
        }
    } else {
        Paging {
            shadow: "__ZXC_BANKM",
            out_keep_bc: "        push bc\n        ld bc,$7FFD\n        out (c),a\n        pop bc\n",
            out_free_bc: "        ld bc,$7FFD\n        out (c),a\n",
        }
    }
}

/// The far-call machinery in main memory: stubs, a trampoline per bank,
/// the return entries and the start-up check (`__zxc_bstart`).
pub fn far_text(m: &Module, p: &Plan, kit: bool) -> String {
    let pg = paging(kit);
    let mut s = String::from("; 128K banking (M8): far-call stubs, trampolines, start-up check\n");
    if !kit {
        s += &format!("__ZXC_BANKM equ ${BANKM:04X}            ; the 128K ROM's copy of port $7FFD\n");
    }
    for f in &m.functions {
        if let Some(b) = p.functions.get(&f.name) {
            s += &format!("{}:  ; far: {} in bank {b}\n        push hl\n        ld hl,{}__b\n        jp __zxc_far{b}\n", f.symbol, f.name, f.symbol);
        }
    }
    let banks: Vec<u8> = {
        let mut v: Vec<u8> = p.functions.values().copied().collect();
        v.sort();
        v.dedup();
        v
    };
    for b in &banks {
        // HL = the body, the caller's HL on the stack, then its return
        // address. The shadow first, then the port (see the module doc).
        s += &format!(
            "__zxc_far{b}:\n\
             \x20       ld (__zxc_fjp{b}+1),hl\n\
             \x20       push af\n\
             \x20       ld a,({sh})\n\
             \x20       ld l,a                  ; the caller's paging\n\
             \x20       and $F8\n\
             \x20       or {b}\n\
             \x20       ld ({sh}),a\n\
             {out}\
             \x20       ld a,l\n\
             \x20       and 7\n\
             \x20       add a,a\n\
             \x20       add a,a\n\
             \x20       add a,a\n\
             \x20       add a,low __zxc_rets\n\
             \x20       ld l,a\n\
             \x20       ld h,high __zxc_rets    ; HL = the return entry for the caller's bank\n\
             \x20       pop af\n\
             \x20       ex (sp),hl              ; it replaces the caller's HL on the stack\n\
             __zxc_fjp{b}:\n\
             \x20       jp 0\n",
            sh = pg.shadow,
            out = pg.out_keep_bc
        );
    }
    if !banks.is_empty() {
        s += "        align 64\n__zxc_rets:                     ; 8 bytes a bank: the callee returns here\n";
        for k in 0..8 {
            s += &format!("        push bc\n        ld b,{k}\n");
            if k < 7 {
                s += "        jr __zxc_ret\n        ds 3\n";
            }
        }
        s += &format!(
            "__zxc_ret:                      ; B = the caller's bank\n\
             \x20       push af\n\
             \x20       ld a,({sh})\n\
             \x20       and $F8\n\
             \x20       or b\n\
             \x20       ld ({sh}),a\n\
             {out}\
             \x20       pop af\n\
             \x20       pop bc\n\
             \x20       ret\n",
            sh = pg.shadow,
            out = pg.out_free_bc
        );
    }
    // Start-up: every bank holds its marker, or this is a 48K (or a 128K
    // with paging locked) and the banks were never loaded.
    // zx-pack's boot code leaves $7FFD = $10 (bank 0, ROM 1), whatever
    // BANKM says (48 BASIC entered by USR 0 has cleared it): BANKM is made
    // to say so too.
    s += "__zxc_bstart:\n        ld bc,$7FFD\n        ld hl,$C000\n";
    if !kit {
        s += "        ld a,$10\n        ld (__ZXC_BANKM),a      ; bank 0, ROM 1: as the boot code left the port\n";
    }
    for b in p.banks() {
        s += &format!("        ld a,{}\n", 0x10 | b);
        s += &format!(
            "        out (c),a\n        ld a,(hl)\n        cp $5A\n        jp nz,.bad\n        inc hl\n        ld a,(hl)\n        dec hl\n        cp {b}\n        jp nz,.bad\n"
        );
    }
    if kit {
        s += "        ld a,$10\n        out (c),a               ; bank 0, ROM 1, as kit_detect leaves it\n        jp __zxc_start\n\
              .bad:   ld a,$10\n        out (c),a\n        ld a,2\n        out ($FE),a             ; red border: the banks are not there\n        di\n        halt\n";
    } else {
        s += "        ld a,$10\n        out (c),a               ; bank 0 again, as BANKM says\n        jp __zxc_start\n\
              .bad:   ld a,$10\n        out (c),a\n        rst 8                   ; \"4 Out of memory\": this program needs a 128K\n        db 3\n";
    }
    s
}

/// Emit the bank sections: each bank's marker, functions, data and
/// zeroed data (stored as zeros: the tape loads the bank).
pub fn emit_banks(m: &Module, out: &Output, own: &Owners, p: &Plan, put: &mut dyn FnMut(&str, Origin)) {
    for b in p.banks() {
        put(&format!("; bank {b} (M8)"), Origin::Gen);
        put(&format!("        bank {b}"), Origin::Gen);
        put(&format!("__zxc_bank{b}:"), Origin::Gen);
        put(&format!("        db $5A,{b}"), Origin::Gen);
        // (Not those with stack arguments: they are always entered
        // through the trampoline, M8.1.)
        let same: HashSet<&str> = m
            .functions
            .iter()
            .enumerate()
            .filter(|(i, f)| p.functions.get(&f.name) == Some(&b) && !stack_args(m, *i))
            .map(|(_, f)| f.symbol.as_str())
            .collect();
        for (i, (l, o)) in out.code.iter().zip(&own.code).enumerate() {
            let Some(k) = o else { continue };
            let f = &m.functions[*k];
            if p.functions.get(&f.name) == Some(&b) {
                put(&bank_line(&l.text(), &f.symbol, &same), Origin::Code(i));
            }
        }
        let in_bank = |o: &Option<usize>| o.is_some_and(|g| p.globals.get(&m.globals[g].name) == Some(&b));
        for (i, (l, o)) in out.data.iter().zip(&own.data).enumerate() {
            if in_bank(o) {
                put(&l.text(), Origin::Data(i));
            }
        }
        for (i, (l, o)) in out.bss.iter().zip(&own.bss).enumerate() {
            if in_bank(o) {
                put(&l.text(), Origin::Bss(i));
            }
        }
        put(&format!("__zxc_bank{b}_end:"), Origin::Gen);
        put("        endbank", Origin::Gen);
    }
}

/// The bank map of a build (the build output shows it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BankMap {
    /// Main memory: start, end (exclusive) and where it must end.
    pub main: (u16, u32, u32),
    /// Far-call stubs and the trampolines' bytes in main memory.
    pub stubs: usize,
    pub far_bytes: u32,
    pub banks: Vec<BankUse>,
    /// Functions automatic placement kept in main memory, and why (M8.1).
    pub kept: Vec<(String, String)>,
    /// Banked functions estimated hot (called in a loop, or from a hot
    /// function; M10b's contention hint), in module order.
    pub hot: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BankUse {
    pub bank: u8,
    /// Bytes used from $C000 (the 2-byte marker included).
    pub used: u32,
    pub functions: Vec<(String, u32)>,
    pub data: Vec<(String, u32)>,
    /// Functions automatic placement put here.
    pub auto: usize,
}

/// Banks the ULA contends on the 128K and +2 (code there runs slower
/// while the screen is drawn); on the +2A and +3 it is banks 4-7.
pub const CONTENDED_128: [u8; 4] = [1, 3, 5, 7];

/// The banks a contention hint may suggest instead: not contended on the
/// 128K/+2, free of the screens (5, 7).
const UNCONTENDED_128: [u8; 2] = [4, 6];

impl BankMap {
    pub fn free(&self, b: u8) -> Option<u32> {
        self.banks.iter().find(|x| x.bank == b).map(|x| BANK_SIZE - x.used)
    }

    /// The contention hint (M10b): hot banked code in a bank the 128K/+2
    /// contend, and the uncontended banks with room for it. `None` when
    /// no hot code is in a contended bank.
    pub fn contention_hint(&self) -> Option<String> {
        let mut parts = Vec::new();
        let mut need = 0u32;
        for b in self.banks.iter().filter(|b| CONTENDED_128.contains(&b.bank)) {
            let hot: Vec<&(String, u32)> = b.functions.iter().filter(|f| self.hot.contains(&f.0)).collect();
            if hot.is_empty() {
                continue;
            }
            let bytes: u32 = hot.iter().map(|f| f.1).sum();
            need += bytes;
            let names: Vec<&str> = hot.iter().take(6).map(|f| f.0.as_str()).collect();
            let more = if hot.len() > 6 { format!(" and {} more", hot.len() - 6) } else { String::new() };
            parts.push(format!("bank {}: {}{more} ({bytes} bytes)", b.bank, names.join(", ")));
        }
        if parts.is_empty() {
            return None;
        }
        let free: Vec<String> = UNCONTENDED_128
            .iter()
            .map(|&k| match self.free(k) {
                Some(n) => format!("bank {k} {n} bytes free"),
                None => format!("bank {k} unused by compiled code ({} bytes)", BANK_SIZE - MARKER),
            })
            .collect();
        let fits: Vec<String> = UNCONTENDED_128
            .iter()
            .filter(|&&k| self.free(k).unwrap_or(BANK_SIZE - MARKER) >= need)
            .map(|k| k.to_string())
            .collect();
        let advice = match fits.first() {
            Some(k) => format!("it all fits in bank {k}"),
            None => "split it between them".to_string(),
        };
        Some(format!(
            "contention: hot code (called in loops or through pointers) is in a bank the 128K and +2 contend, where it runs slower while the screen is drawn: {}. \
             Not contended there: {} ({advice}). (The +2A and +3 contend banks 4-7 instead.)",
            parts.join("; "),
            free.join(", ")
        ))
    }
}

/// Functions estimated hot: called inside a loop of their caller, called
/// through a pointer (a callback: the Kit's front end calls a game's
/// `frame` every frame from its own loop), or called by a hot function
/// (M10b). No profile: a frame loop's callees all count.
pub fn hot_functions(m: &Module) -> Vec<bool> {
    use zxc_ir::{Callee, Op};
    let index: HashMap<&str, usize> = m.functions.iter().enumerate().map(|(i, f)| (f.name.as_str(), i)).collect();
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let mut hot = cg.address_taken.clone();
    let mut calls: Vec<Vec<usize>> = vec![Vec::new(); m.functions.len()];
    let mut work: Vec<usize> = (0..hot.len()).filter(|&i| hot[i]).collect();
    for (i, f) in m.functions.iter().enumerate() {
        let loops = zxc_ir::passes::loops::Loops::new(f);
        for (bi, b) in f.blocks.iter().enumerate() {
            let in_loop = loops.depth.get(bi).copied().unwrap_or(0) > 0;
            for x in &b.insts {
                if let Op::Call(Callee::Direct(c), _) = &x.op
                    && let Some(&k) = index.get(c.as_str())
                {
                    calls[i].push(k);
                    if in_loop && !hot[k] {
                        hot[k] = true;
                        work.push(k);
                    }
                }
            }
        }
    }
    while let Some(i) = work.pop() {
        for &k in &calls[i] {
            if !hot[k] {
                hot[k] = true;
                work.push(k);
            }
        }
    }
    hot
}

impl fmt::Display for BankMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (s, e, lim) = self.main;
        writeln!(f, "bank map (128K):")?;
        writeln!(
            f,
            "  main     ${s:04X}-${:04X} {:>6} bytes, {} free below ${lim:04X} (far calls: {}, {} bytes)",
            e.saturating_sub(1),
            e.saturating_sub(s as u32),
            lim.saturating_sub(e),
            count(self.stubs, "stub"),
            self.far_bytes
        )?;
        for b in &self.banks {
            let code: u32 = b.functions.iter().map(|x| x.1).sum();
            let data: u32 = b.data.iter().map(|x| x.1).sum();
            write!(
                f,
                "  bank {}   {:>5} of {BANK_SIZE} bytes, {:>5} free: {} ({code} bytes), {} ({data} bytes)",
                b.bank,
                b.used,
                BANK_SIZE - b.used,
                count(b.functions.len(), "function"),
                count(b.data.len(), "variable")
            )?;
            if b.auto > 0 {
                write!(f, ", {} placed automatically", b.auto)?;
            }
            writeln!(f)?;
        }
        if !self.kept.is_empty() {
            writeln!(f, "  kept in main memory by automatic placement: {}", count(self.kept.len(), "function"))?;
            for (name, why) in self.kept.iter().take(8) {
                writeln!(f, "    {name}: {why}")?;
            }
            if self.kept.len() > 8 {
                writeln!(f, "    and {} more", self.kept.len() - 8)?;
            }
        }
        if let Some(h) = self.contention_hint() {
            writeln!(f, "  {h}")?;
        }
        Ok(())
    }
}

/// The bank map from the assembled program.
pub fn bank_map(m: &Module, p: &Plan, a: &z80_asm::Assembly, main: (u16, u32, u32), sizes: &[u32]) -> BankMap {
    let mut banks = Vec::new();
    for b in p.banks() {
        let end = a.symbol(&format!("__zxc_bank{b}_end")).map_or(0xC000, |e| if e == 0 { 0x10000 } else { e as u32 });
        let mut functions = Vec::new();
        let mut auto = 0;
        for (i, f) in m.functions.iter().enumerate() {
            if p.functions.get(&f.name) == Some(&b) {
                functions.push((f.name.clone(), sizes[i]));
                auto += p.auto.contains(&f.name) as usize;
            }
        }
        let data = m.globals.iter().filter(|g| p.globals.get(&g.name) == Some(&b)).map(|g| (g.name.clone(), g.size as u32)).collect();
        banks.push(BankUse { bank: b, used: end - 0xC000, functions, data, auto });
    }
    let stubs = p.functions.len();
    let far_bytes = match (a.symbol("__zxc_bstart"), a.symbol(&format!("__zxc_far{}", p.banks().first().copied().unwrap_or(0)))) {
        _ if stubs == 0 => 0,
        (Some(e), Some(s)) if e > s => (e - s) as u32,
        _ => 0,
    };
    let hot = hot_functions(m);
    let hot = m.functions.iter().enumerate().filter(|(i, f)| hot[*i] && p.functions.contains_key(&f.name)).map(|(_, f)| f.name.clone()).collect();
    BankMap { main, stubs, far_bytes, banks, kept: p.kept.clone(), hot }
}

/// Calls and jumps from banked code to routines at $C000-$FFFF outside
/// its bank (the Kit's mirror, code in bank 0): errors (the bank paged in
/// hides them).
pub fn check_far_targets(m: &Module, out: &Output, own: &Owners, p: &Plan, a: &z80_asm::Assembly) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let mut told = HashSet::new();
    let banked: HashSet<&str> = m.functions.iter().filter(|f| p.functions.contains_key(&f.name)).map(|f| f.symbol.as_str()).collect();
    for (l, o) in out.code.iter().zip(&own.code) {
        let Some(k) = o else { continue };
        let f = &m.functions[*k];
        let Some(b) = p.functions.get(&f.name) else { continue };
        let text = l.text();
        let t = text.trim_start();
        let (mn, ops) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        if !(mn == "call" || mn == "jp") {
            continue;
        }
        let target = ops.rsplit(',').next().unwrap_or("").trim();
        // (M11's shared stubs, `__zxc_olN`, sit in the bank of the code
        // that calls them: zxc_z80::outline)
        if target.starts_with('.') || target.starts_with("__zxc_ol") || banked.contains(target) {
            continue;
        }
        if let Some(addr) = a.symbol(target)
            && addr >= 0xC000
            && told.insert((f.name.clone(), target.to_string()))
        {
            errors.push(format!(
                "{} (in bank {b}) calls {target} at ${addr:04X}, where bank {b} is paged in instead: banked code can only call routines below $C000; keep {} in main memory",
                f.name, f.name
            ));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// Routines that page $C000-$FFFF (or load a bank there) by design: never
/// safe for banked code, whatever their code looks like.
const PAGING: [&str; 7] = ["page_c000", "db_begin", "db_end", "db_other", "page_out", "bk_load", "bank_set"];

/// What the hand-written code of a program tells banking (M10b).
#[derive(Clone, Debug, Default)]
pub struct Hand {
    /// Routines (symbols) that never page $C000-$FFFF nor use memory there.
    pub safe: HashSet<String>,
    /// Every identifier the hand-written sources name (the C functions
    /// among them are called from hand-written code).
    pub named: HashSet<String>,
}

/// Functions hand-written code may call (named there, or whose address
/// is taken: a callback), that use memory through a pointer they are
/// given or read (or at a fixed address at $C000-$FFFF): how they are
/// called (M10b). Banked, such a function runs with its own bank at
/// $C000, so a pointer to the back screen or the sprite data there would
/// reach its bank instead.
fn callbacks_using_pointers(m: &Module, cg: &zxc_ir::passes::callgraph::CallGraph, hand: &Hand) -> Vec<Option<String>> {
    m.functions
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let how = if hand.named.contains(&f.symbol) {
                "it is called from hand-written code"
            } else if cg.address_taken[i] {
                "it is called through a pointer (a callback)"
            } else {
                return None;
            };
            uses_given_pointer(f).then(|| how.to_string())
        })
        .collect()
}

/// A load or store through a pointer the function is given (computed
/// from a parameter), or at a fixed address at $C000-$FFFF. (Pointers it
/// reads from its program's variables are the program's own: main memory,
/// or banked data, which `check_data_refs` and the warnings check.)
fn uses_given_pointer(f: &zxc_ir::Function) -> bool {
    use zxc_ir::{CastOp, Op};
    let mut defs: HashMap<zxc_ir::Value, &Op> = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(r) = i.res {
                defs.insert(r, &i.op);
            }
        }
    }
    let params: HashSet<zxc_ir::Value> = f.blocks.first().map(|b| b.params.iter().copied().collect()).unwrap_or_default();
    // (Debug builds keep parameters in frame slots.)
    let mut param_slots = HashSet::new();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Op::Store(q, v, _) = &i.op
            && params.contains(v)
            && let Some(Op::SlotAddr(s)) = defs.get(q)
        {
            param_slots.insert(*s);
        }
    }
    // A parameter's value, or a constant at $C000-$FFFF.
    let given = |mut v: zxc_ir::Value| -> bool {
        for _ in 0..64 {
            if params.contains(&v) {
                return true;
            }
            match defs.get(&v) {
                Some(Op::Load(q, _)) if matches!(defs.get(q), Some(Op::SlotAddr(s)) if param_slots.contains(s)) => return true,
                Some(Op::PtrAdd(p, _)) => v = *p,
                Some(Op::Const(k)) => return (*k as u16) >= 0xC000,
                Some(Op::Cast(CastOp::IntToPtr | CastOp::PtrToInt | CastOp::Zext, x)) => v = *x,
                Some(Op::Bin(zxc_ir::BinOp::Add | zxc_ir::BinOp::Sub | zxc_ir::BinOp::Or, a, _)) => v = *a,
                _ => return false,
            }
        }
        false
    };
    f.blocks.iter().flat_map(|b| &b.insts).any(|i| match &i.op {
        Op::Load(p, _) | Op::Store(p, _, _) => given(*p),
        _ => false,
    })
}

/// Explicitly banked functions that hand-written code calls (or that are
/// called through a pointer) and use memory through a pointer: warnings
/// (M10b). They run with their bank at $C000-$FFFF, so a pointer their
/// caller gives into the back screen, the sprite data or the mirror up
/// there reaches the bank instead.
pub fn callback_warnings(m: &Module, p: &Plan, hand: &Hand) -> Vec<String> {
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let given = callbacks_using_pointers(m, &cg, hand);
    let mut w = Vec::new();
    for (i, f) in m.functions.iter().enumerate() {
        let (Some(b), Some(how)) = (p.functions.get(&f.name), &given[i]) else { continue };
        if p.auto.contains(&f.name) {
            continue;
        }
        w.push(format!(
            "warning: {} (bank {b}): {how} and uses memory through a pointer; it runs with bank {b} at $C000-$FFFF, \
             so a pointer it is given up there (the back screen, sprite data, the mirror) reaches bank {b} instead. Keep {} in main memory if it may get one",
            f.name, f.name
        ));
    }
    w
}

/// Banked functions that return a pointer to their bank's data (or one
/// read from it) to callers outside the bank: warnings (M10b). The
/// pointer is valid only while that bank is paged in, so only in the
/// bank's own code.
pub fn returned_pointer_warnings(m: &Module, p: &Plan) -> Vec<String> {
    use zxc_ir::{CastOp, Op, Term};
    if p.globals.is_empty() {
        return Vec::new();
    }
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let mut w = Vec::new();
    for (i, f) in m.functions.iter().enumerate() {
        let Some(&b) = p.functions.get(&f.name) else { continue };
        let mut defs: HashMap<zxc_ir::Value, &Op> = HashMap::new();
        for bl in &f.blocks {
            for x in &bl.insts {
                if let Some(r) = x.res {
                    defs.insert(r, &x.op);
                }
            }
        }
        // The banked variable a value points into (or was read from).
        let into = |mut v: zxc_ir::Value| -> Option<(String, bool)> {
            let mut read = false;
            for _ in 0..64 {
                match defs.get(&v) {
                    Some(Op::PtrAdd(q, _)) => v = *q,
                    Some(Op::Cast(CastOp::IntToPtr | CastOp::PtrToInt, x)) => v = *x,
                    Some(Op::Bin(zxc_ir::BinOp::Add | zxc_ir::BinOp::Sub, a, _)) => v = *a,
                    Some(Op::Load(q, _)) if !read => {
                        read = true;
                        v = *q;
                    }
                    Some(Op::Addr(g, _)) => return (p.globals.get(g) == Some(&b)).then(|| (g.clone(), read)),
                    _ => return None,
                }
            }
            None
        };
        let mut found: Option<(String, bool)> = None;
        for bl in &f.blocks {
            if let Term::Ret(Some(v)) = &bl.term
                && matches!(f.ret, Some(zxc_ir::Ty::Ptr | zxc_ir::Ty::I16))
                && let Some(x) = into(*v)
            {
                // A value read from the data is a pointer only when the
                // function returns one.
                if !x.1 || f.ret == Some(zxc_ir::Ty::Ptr) {
                    found = Some(x);
                    break;
                }
            }
        }
        let Some((g, read)) = found else { continue };
        let outside: Vec<&str> = (0..m.functions.len())
            .filter(|&k| cg.callees[k].contains(&i) && p.functions.get(&m.functions[k].name) != Some(&b))
            .map(|k| m.functions[k].name.as_str())
            .collect();
        if outside.is_empty() && !cg.address_taken[i] {
            continue;
        }
        let who = if outside.is_empty() { "callers through a pointer".to_string() } else { outside.iter().take(3).copied().collect::<Vec<_>>().join(", ") };
        let what = if read { format!("a pointer read from {g}") } else { format!("a pointer into {g}") };
        w.push(format!(
            "warning: {} (bank {b}) returns {what} (bank {b}) to {who}, outside bank {b}: what it points to is there only while bank {b} is paged in (in bank {b}'s code). \
             Use it in bank {b}, or put {g} in main memory",
            f.name
        ));
    }
    w
}

/// Every hand-written routine (by symbol) the program calls, but those
/// that page by design: automatic placement's probe build takes them as
/// safe to lay the program out (M10b; see `safe_routines`).
pub fn hand_routines(m: &Module) -> HashSet<String> {
    m.externs
        .iter()
        .filter(|e| m.function(&e.name).is_none() && !e.symbol.starts_with("__zxc_") && !PAGING.contains(&e.symbol.as_str()))
        .map(|e| e.symbol.clone())
        .collect()
}

/// What the hand-written sources say (`Hand`): the identifiers they name,
/// and the routines (by symbol) that never page $C000-$FFFF nor use
/// memory there (M10b), so banked code may call them and automatic
/// placement may bank their callers: those whose contract says `pages
/// none` (in the hand-written sources or the bindings), and, given the
/// program's assembly, those whose code provably does neither
/// (`zxc_contract::pages::high_use`: no OUT to a paging port, no call of
/// a paging routine, the ROM or a run-time target, no fixed address at
/// $C000-$FFFF). Kit routines such as `rand` and `bcd_add` qualify;
/// `spr2_blit` does not.
pub fn hand_info(m: &Module, sources: &[&str], a: Option<&z80_asm::Assembly>) -> Hand {
    let mut decls = zxc_contract::Declarations::default();
    let mut named = HashSet::new();
    for t in sources {
        decls.extend(zxc_contract::parse_source(t));
        named.extend(crate::identifiers(t));
    }
    let safe = safe_set(m, &decls, a);
    Hand { safe, named }
}

fn safe_set(m: &Module, decls: &zxc_contract::Declarations, a: Option<&z80_asm::Assembly>) -> HashSet<String> {
    let mut marked: HashSet<String> = decls.contracts.iter().filter(|c| c.pages_none).map(|c| c.name.clone()).collect();
    for e in &m.externs {
        if let Some(t) = &e.contract
            && zxc_contract::parse_one(t).is_ok_and(|c| c.pages_none)
        {
            marked.insert(e.symbol.clone());
        }
    }
    let hand: Vec<&str> =
        m.externs.iter().filter(|e| m.function(&e.name).is_none() && !e.symbol.starts_with("__zxc_")).map(|e| e.symbol.as_str()).collect();
    let mut safe: HashSet<String> = hand.iter().filter(|s| marked.contains(**s)).map(|s| s.to_string()).collect();
    let Some(a) = a else { return safe };
    let mut mem = vec![0u8; 65536];
    for (start, bytes) in &a.chunks {
        for (i, b) in bytes.iter().enumerate() {
            mem[(*start as usize + i) & 0xFFFF] = *b;
        }
    }
    let at = |n: &str| a.symbol(n);
    let good: HashSet<u16> = marked.iter().filter_map(|n| at(n)).collect();
    let bad: HashSet<u16> = PAGING.iter().filter_map(|n| at(n)).collect();
    let sites: HashSet<u16> = decls.patches.iter().filter_map(|p| at(&p.site)).collect();
    for s in hand {
        if safe.contains(s) || PAGING.contains(&s) {
            continue;
        }
        let Some(entry) = at(s) else { continue };
        let known = |x: u16| {
            if bad.contains(&x) {
                Some(false)
            } else if good.contains(&x) {
                Some(true)
            } else {
                None
            }
        };
        let patched = |pc: u16| sites.contains(&pc) || sites.contains(&pc.wrapping_add(1));
        // Its pointer outputs (from its contract, in the sources or the bindings).
        let c = decls.contract(s).cloned().or_else(|| m.externs.iter().find(|e| e.symbol == s).and_then(|e| e.contract.as_ref()).and_then(|t| zxc_contract::parse_one(t).ok()));
        let outs: Vec<String> = c
            .iter()
            .flat_map(|c| c.outputs.iter())
            .filter(|p| matches!(p.ty, zxc_contract::CType::Ptr(_)))
            .filter_map(|p| match &p.loc {
                zxc_contract::Loc::Reg16(r) => Some(r.clone()),
                _ => None,
            })
            .collect();
        let outs: Vec<&str> = outs.iter().map(|x| x.as_str()).collect();
        if zxc_contract::pages::high_use(entry, &|x| mem[x as usize], &known, &patched, &outs).is_none() {
            safe.insert(s.to_string());
        }
    }
    safe
}

/// Kit profile: hand-written routines called from banked code run with
/// the function's bank at $C000-$FFFF. A warning per build naming them:
/// they must not read the Kit's tables up there (glyph planes, the
/// mirror) nor page themselves (`page_c000`, `db_begin`, `bk_load`).
pub fn kit_warnings(m: &Module, out: &Output, own: &Owners, p: &Plan, safe: &HashSet<String>) -> Vec<String> {
    // (M10b: not the routines known never to page or use $C000-$FFFF.)
    let externs: HashSet<&str> =
        m.externs.iter().filter(|e| m.function(&e.name).is_none() && !safe.contains(&e.symbol)).map(|e| e.symbol.as_str()).collect();
    let mut calls: Vec<(String, u8, Vec<String>)> = Vec::new();
    for (l, o) in out.code.iter().zip(&own.code) {
        let Some(k) = o else { continue };
        let f = &m.functions[*k];
        let Some(&b) = p.functions.get(&f.name) else { continue };
        let text = l.text();
        let t = text.trim_start();
        let (mn, ops) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        if !(mn == "call" || mn == "jp") {
            continue;
        }
        let callee = ops.rsplit(',').next().unwrap_or("").trim().to_string();
        if externs.contains(callee.as_str()) {
            match calls.iter_mut().find(|c| c.0 == f.name) {
                Some(c) if c.2.contains(&callee) => {}
                Some(c) => c.2.push(callee),
                None => calls.push((f.name.clone(), b, vec![callee])),
            }
        }
    }
    if calls.is_empty() {
        return Vec::new();
    }
    let list: Vec<String> = calls.iter().take(6).map(|(f, b, c)| format!("{f} (bank {b}): {}", c.join(", "))).collect();
    let more = if calls.len() > 6 { format!(" and {} more functions", calls.len() - 6) } else { String::new() };
    vec![format!(
        "warning: banked code calls hand-written routines, which then run with that bank at $C000-$FFFF: {}{more}. \
         They must not use what the Kit keeps up there (the glyph planes, the mirror) nor page $C000 themselves (page_c000, db_begin, bk_load): \
         call those from functions in main memory",
        list.join("; ")
    )]
}

/// `1 function`, `2 functions`.
fn count(n: usize, what: &str) -> String {
    if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}
