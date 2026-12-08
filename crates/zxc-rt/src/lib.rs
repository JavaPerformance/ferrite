//! The zxc runtime library: Z80 assembler modules with `;@` contracts
//! (start-up, multiplication, division, variable shifts, 32-bit operand
//! scratch, `<string.h>`, `<stdlib.h>`), the C library headers, and the
//! table of which module provides which symbol. Only the modules a program
//! uses are assembled (see [`closure`]), and of those only the routines it
//! reaches (the driver's `strip.rs`, M12a; README "Linking by routine").
//!
//! The compiler's code calls the helpers through their contracts; the
//! contracts are checked against the assembled code by `zxc-contract`'s
//! checker in this crate's tests, and every helper is tested on the Z80
//! core against a reference implementation.

#![forbid(unsafe_code)]

use zxc_contract::Declarations;

/// One runtime module.
#[derive(Clone, Copy, Debug)]
pub struct RtModule {
    pub name: &'static str,
    pub source: &'static str,
    /// Modules whose symbols this one uses.
    pub needs: &'static [&'static str],
}

pub const MODULES: &[RtModule] = &[
    RtModule { name: "start", source: include_str!("../asm/start.asm"), needs: &[] },
    RtModule { name: "init", source: include_str!("../asm/init.asm"), needs: &[] },
    RtModule { name: "mul", source: include_str!("../asm/mul.asm"), needs: &["scratch"] },
    RtModule { name: "div", source: include_str!("../asm/div.asm"), needs: &["scratch"] },
    RtModule { name: "shift", source: include_str!("../asm/shift.asm"), needs: &[] },
    RtModule { name: "scratch", source: include_str!("../asm/scratch.asm"), needs: &[] },
    RtModule { name: "string", source: include_str!("../asm/string.asm"), needs: &[] },
    RtModule { name: "stdlib", source: include_str!("../asm/stdlib.asm"), needs: &["div", "start"] },
    RtModule { name: "heap", source: include_str!("../asm/heap.asm"), needs: &["report"] },
    RtModule { name: "report", source: include_str!("../asm/report.asm"), needs: &[] },
    // BASIC (M2): strings, decimal numbers, PRINT, ROM statements.
    RtModule { name: "bnum", source: include_str!("../asm/bnum.asm"), needs: &[] },
    RtModule { name: "bstr", source: include_str!("../asm/bstr.asm"), needs: &["heap", "bnum"] },
    RtModule { name: "bprint", source: include_str!("../asm/bprint.asm"), needs: &["bnum"] },
    RtModule { name: "bsys", source: include_str!("../asm/bsys.asm"), needs: &["bstr"] },
    // The kit profile's start-up: replaces "start" (see `closure_in`).
    RtModule { name: "kitstart", source: include_str!("../asm/kitstart.asm"), needs: &[] },
    // BASIC B2 (M6): Float and Fixed. `fcalc` is the ROM calculator's
    // arithmetic; `fown` has the same entry points without the ROM
    // ([compile] float = "own", see `closure_for`).
    RtModule { name: "fconv", source: include_str!("../asm/fconv.asm"), needs: &["bnum"] },
    RtModule { name: "fmath", source: include_str!("../asm/fmath.asm"), needs: &["bsys", "bprint", "bstr"] },
    RtModule { name: "fcalc", source: include_str!("../asm/fcalc.asm"), needs: &["fmath"] },
    RtModule { name: "fown", source: include_str!("../asm/fown.asm"), needs: &["ferr"] },
    RtModule { name: "ferr", source: include_str!("../asm/ferr.asm"), needs: &[] },
    RtModule { name: "ferrkit", source: include_str!("../asm/ferrkit.asm"), needs: &["report"] },
    RtModule { name: "fixed", source: include_str!("../asm/fixed.asm"), needs: &["bnum", "bprint", "mul"] },
    RtModule { name: "bdata", source: include_str!("../asm/bdata.asm"), needs: &["ferr"] },
    RtModule { name: "bgfx", source: include_str!("../asm/bgfx.asm"), needs: &["bprint", "ferr"] },
    RtModule { name: "bgscr", source: include_str!("../asm/bgscr.asm"), needs: &["bgfx", "bstr"] },
    RtModule { name: "bgrom", source: include_str!("../asm/bgrom.asm"), needs: &["bgfx"] },
    RtModule { name: "bstyle", source: include_str!("../asm/bstyle.asm"), needs: &["bprint"] },
    // C <stdio.h> (M6): the printf family's formatter (sprintf) and the
    // console (printf, puts, putchar through bprint).
    RtModule { name: "stdfmt", source: include_str!("../asm/stdfmt.asm"), needs: &[] },
    RtModule { name: "stdio", source: include_str!("../asm/stdio.asm"), needs: &["stdfmt", "bprint"] },
    // BASIC through the ROM (rom profile only): LOAD/SAVE/VERIFY and the
    // ZX Printer.
    RtModule { name: "tape", source: include_str!("../asm/tape.asm"), needs: &[] },
    RtModule { name: "lprint", source: include_str!("../asm/lprint.asm"), needs: &[] },
    // M10b: the table `1 << n` reads for a byte result (no code).
    RtModule { name: "bits", source: include_str!("../asm/bits.asm"), needs: &[] },
];

/// Modules that replace another one in some programs (their labels
/// duplicate it): (module, the one it replaces).
pub const VARIANTS: &[(&str, &str)] = &[("kitstart", "start"), ("fown", "fcalc"), ("ferrkit", "ferr")];

/// Zeroed variables of runtime modules: (module, label, bytes). The
/// driver puts them with the compiled code's zeroed data
/// (`__zxc_bss`..`__zxc_bss_end`).
pub const BSS: &[(&str, &str, u16)] = &[
    ("heap", "__zxc_heap_head", 2),
    ("heap", "__zxc_heap_ready", 1),
    ("tape", "__zxc_tape_hdr", 34),
    ("report", "__zxc_report_code", 1),
    ("bdata", "__zxc_read_zero", 5),
    ("bgfx", "__zxc_g_v", 9),
    ("bnum", "__zxc_num_buf", 10),
    ("bnum", "__zxc_num_p", 2),
    ("bstr", "__zxc_str_a", 2),
    ("bstr", "__zxc_str_b", 2),
    ("bstr", "__zxc_str_n", 2),
    ("bprint", "__zxc_pr_row", 1),
    ("bprint", "__zxc_pr_col", 1),
    ("bprint", "__zxc_pr_ctl", 1),
    ("bprint", "__zxc_pr_arg", 1),
    ("bprint", "__zxc_pr_nl", 1),
    ("bprint", "__zxc_pr_gfx", 8),
    ("bstyle", "__zxc_pr_sty", 1),
    ("bsys", "__zxc_rnd_seed", 2),
    ("bsys", "__zxc_fp_p", 2),
    ("bsys", "__zxc_fp_buf", 16),
    ("fcalc", "__zxc_ftmp", 5),
    ("fown", "__zxc_fown_tmp", 16),
    ("fixed", "__zxc_fix_a", 4),
    ("fixed", "__zxc_fix_b", 4),
    ("fixed", "__zxc_fix_p", 8),
    ("fixed", "__zxc_fix_n", 1),
    ("stdfmt", "__zxc_pf_n", 2),
    ("stdfmt", "__zxc_pf_buf", 2),
    ("stdfmt", "__zxc_pf_lim", 2),
    ("stdfmt", "__zxc_pf_ap", 2),
    ("stdfmt", "__zxc_pf_fmt", 2),
    ("stdfmt", "__zxc_pf_flg", 1),
    ("stdfmt", "__zxc_pf_cv", 1),
    ("stdfmt", "__zxc_pf_wid", 2),
    ("stdfmt", "__zxc_pf_prec", 2),
    ("stdfmt", "__zxc_pf_pre", 3),
    ("stdfmt", "__zxc_pf_nz", 2),
    ("stdfmt", "__zxc_pf_p", 2),
    ("stdfmt", "__zxc_pf_dig", 12),
];

/// Symbols the driver defines for the runtime: the heap region
/// (`__zxc_heap`, `__zxc_heap_end`), `__ZXC_CHECKS` (1 with `[compile]
/// checks`) and, in the kit profile, the Kit's `STACK_TOP`.
pub const DRIVER_SYMBOLS: &[&str] = &["__zxc_heap", "__zxc_heap_end", "__ZXC_CHECKS", "__ZXC_GYMAX", "__ZXC_STYLE"];

/// The Game Kit's pixel module (`games/kit/pixel.asm`), which BASIC's
/// graphics (`bgfx`) draw with: the driver links it, stripped to what is
/// used, when the program has no Kit `pixel` module of its own, with
/// `GX_TAB` (1280 bytes, page-aligned) in the zeroed data.
pub const KIT_PIXEL: &str = include_str!("../../../games/kit/pixel.asm");

/// The default heap size in bytes (zxbc's).
pub const DEFAULT_HEAP: u16 = 4768;

/// Which start-up a program gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Runtime {
    /// Returns to BASIC (`start`).
    #[default]
    Rom,
    /// The Kit owns the machine (`kitstart`).
    Kit,
}

/// C library headers (`#include <name>`).
pub const HEADERS: &[(&str, &str)] = &[
    ("string.h", include_str!("../include/string.h")),
    ("stdlib.h", include_str!("../include/stdlib.h")),
    ("zx.h", include_str!("../include/zx.h")),
    ("stdio.h", include_str!("../include/stdio.h")),
];

pub fn header(name: &str) -> Option<&'static str> {
    HEADERS.iter().find(|(n, _)| *n == name).map(|(_, t)| *t)
}

pub fn module(name: &str) -> Option<&'static RtModule> {
    MODULES.iter().find(|m| m.name == name)
}

/// Global labels defined by a module (`name:` in column 1).
pub fn labels(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|l| {
            let first = l.chars().next()?;
            if !(first.is_ascii_alphabetic() || first == '_') {
                return None;
            }
            let n = l.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
            l[n..].starts_with(':').then(|| &l[..n])
        })
        .collect()
}

/// The module defining `symbol` (the rom profile's start-up for
/// `__zxc_start`/`__zxc_exit`).
pub fn module_for(symbol: &str) -> Option<&'static RtModule> {
    MODULES.iter().find(|m| !is_variant(m.name) && labels(m.source).contains(&symbol))
}

/// Does this module replace another one (`VARIANTS`)?
pub fn is_variant(name: &str) -> bool {
    VARIANTS.iter().any(|(v, _)| *v == name)
}

/// Every module needed for these symbols (dependencies included), in
/// table order. Unknown symbols are returned in the error.
pub fn closure(symbols: &[&str]) -> Result<Vec<&'static RtModule>, Vec<String>> {
    closure_in(symbols, Runtime::Rom)
}

/// [`closure`] for a runtime: the kit profile gets `kitstart` instead of
/// `start`.
pub fn closure_in(symbols: &[&str], rt: Runtime) -> Result<Vec<&'static RtModule>, Vec<String>> {
    closure_for(symbols, rt, false)
}

/// [`closure_in`] with the Float implementation: `own_float` links
/// `fown` instead of the ROM calculator's `fcalc`.
pub fn closure_for(symbols: &[&str], rt: Runtime, own_float: bool) -> Result<Vec<&'static RtModule>, Vec<String>> {
    let swap = |n: &'static str| -> &'static str {
        match n {
            "start" if rt == Runtime::Kit => "kitstart",
            "ferr" if rt == Runtime::Kit => "ferrkit",
            "fcalc" if own_float => "fown",
            _ => n,
        }
    };
    let mut want: Vec<&'static str> = Vec::new();
    let mut missing = Vec::new();
    for s in symbols {
        match module_for(s) {
            Some(m) => want.push(swap(m.name)),
            None => missing.push(s.to_string()),
        }
    }
    if !missing.is_empty() {
        return Err(missing);
    }
    let mut i = 0;
    while i < want.len() {
        for n in module(want[i]).map_or(&[][..], |m| m.needs) {
            let n = swap(n);
            if !want.contains(&n) {
                want.push(n);
            }
        }
        i += 1;
    }
    // In table order, a variant where its original stands.
    let mut out = Vec::new();
    for m in MODULES.iter().filter(|m| !is_variant(m.name)) {
        let n = swap(m.name);
        if want.contains(&n) {
            out.push(module(n).unwrap());
        }
    }
    Ok(out)
}

/// The contracts of every runtime routine.
pub fn contracts() -> Declarations {
    let mut all = Declarations::default();
    for m in MODULES.iter().filter(|m| !is_variant(m.name)) {
        let d = zxc_contract::parse_source(m.source);
        all.contracts.extend(d.contracts);
        all.vars.extend(d.vars);
        all.consts.extend(d.consts);
        all.errors.extend(d.errors);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_consistent() {
        let d = contracts();
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        // Every contract names a label of its module.
        for m in MODULES {
            let labels = labels(m.source);
            for c in zxc_contract::parse_source(m.source).contracts {
                assert!(labels.contains(&c.name.as_str()), "{}: no label {}", m.name, c.name);
            }
        }
        let c = closure(&["__zxc_sdiv32", "__zxc_abs"]).unwrap();
        let names: Vec<&str> = c.iter().map(|m| m.name).collect();
        assert_eq!(names, ["start", "div", "scratch", "stdlib"]);
        let c = closure_in(&["__zxc_start", "__zxc_free"], Runtime::Kit).unwrap();
        let names: Vec<&str> = c.iter().map(|m| m.name).collect();
        assert_eq!(names, ["kitstart", "heap", "report"]);
        assert!(closure(&["nope"]).is_err());
        assert!(header("string.h").unwrap().contains("__zxc_memcpy"));
    }
}
