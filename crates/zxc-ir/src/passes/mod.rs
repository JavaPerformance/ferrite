//! Optimisation and analysis passes. Every pass keeps the IR valid
//! (`verify`) and keeps or merges source locations by fixed rules.

pub mod bytes;
pub mod callgraph;
pub mod chain;
pub mod cfg;
pub mod debugify;
pub mod globals;
pub mod gvn;
pub mod idioms;
pub mod inline;
pub mod loops;
pub mod lsr;
pub mod mem2reg;
pub mod narrow;
pub mod pgo;
pub mod range;
pub mod reverse;
pub mod rotate;
pub mod simplify;
pub mod sink;
pub mod split;
pub mod tailrec;
pub mod unroll;

use crate::Module;

/// Pass switches (`-fno-...`).
#[derive(Clone, Debug)]
pub struct Options {
    pub mem2reg: bool,
    pub simplify: bool,
    /// Promote scalar globals inside the functions using them.
    pub globals: bool,
    /// Compute in bytes where only bytes matter.
    pub narrow: bool,
    /// Loop tests at the bottom.
    pub rotate: bool,
    /// Byte fill and copy loops as memset and memcpy.
    pub idioms: bool,
    /// Pure computations moved down to their first use in a statement.
    pub sink: bool,
    /// Common subexpressions, loads forwarded from stores, constant
    /// chains, conditions as branches.
    pub gvn: bool,
    /// Small counted loops copied once per iteration.
    pub unroll: bool,
    /// Values an inner loop only carries through kept in memory there.
    pub split: bool,
    /// Compiled functions copied into their callers (`inline.rs`).
    pub inline: bool,
    /// Self tail calls as loops (`tailrec.rs`).
    pub tailrec: bool,
    /// 16-bit or/xor/and of shifted bytes computed byte by byte
    /// (`bytes.rs`).
    pub bytes: bool,
    /// The size profile (`opt = "size"`, `-Os`): no transformation that
    /// grows the code (unrolling; inlining only where it shrinks).
    pub size: bool,
    /// Function names hand-written assembler refers to (never removed
    /// after inlining).
    pub keep: Vec<String>,
    /// A stored profile (`pgo.rs`): hot call sites inlined first, cold
    /// code not grown.
    pub profile: Option<std::sync::Arc<pgo::Profile>>,
    /// M7.1 (`zxc --next`): pointer induction variables for indexed
    /// array accesses in loops (`lsr.rs`).
    pub lsr: bool,
    /// M7.1: `x > a && x < b` as one compare (`range.rs`).
    pub range: bool,
    /// M9: bytes through block parameters and switches (`narrow::phis`).
    pub phi8: bool,
    /// M10a: byte trip counters reversed to count down to zero, for DJNZ
    /// (`reverse.rs`).
    pub reverse: bool,
    /// Register allocation round 1 (`ptr-chain`, `--next`):
    /// `p + K2` after `p + K1` in a block computed from `p + K1` when `p`
    /// dies there (`chain.rs`).
    pub chain: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            mem2reg: true,
            simplify: true,
            globals: true,
            narrow: true,
            rotate: true,
            idioms: true,
            sink: true,
            gvn: true,
            unroll: true,
            split: true,
            inline: true,
            tailrec: true,
            bytes: true,
            size: false,
            keep: Vec::new(),
            profile: None,
            lsr: false,
            range: false,
            phi8: false,
            reverse: false,
            chain: false,
        }
    }
}

impl Options {
    /// The `debug` profile: variables stay in their homes (no mem2reg);
    /// only folding that cannot move code across statements.
    pub fn debug() -> Options {
        Options {
            mem2reg: false,
            simplify: false,
            globals: false,
            narrow: false,
            rotate: false,
            idioms: false,
            sink: false,
            gvn: false,
            unroll: false,
            split: false,
            inline: false,
            tailrec: false,
            bytes: false,
            size: false,
            keep: Vec::new(),
            profile: None,
            lsr: false,
            range: false,
            phi8: false,
            reverse: false,
            chain: false,
        }
    }
}

/// The M1 pipeline: mem2reg, then simplification to a fixed point. In the
/// `debug` profile only unreachable blocks are removed.
pub fn run(m: &mut Module, o: &Options) {
    // Inlining first (it weighs cleaned-up copies of the callees); the
    // per-function pipeline below cleans up the result.
    if o.inline && o.mem2reg && o.simplify {
        inline::run(m, &inline::Options { size: o.size, keep: o.keep.clone(), profile: o.profile.clone() });
    }
    if o.globals && o.mem2reg {
        for f in &mut m.functions {
            simplify::remove_unreachable(f);
        }
        globals::run(m);
    }
    let sizes: std::collections::HashMap<String, u16> =
        m.globals.iter().filter(|g| !g.external).map(|g| (g.name.clone(), g.size)).collect();
    for f in &mut m.functions {
        simplify::remove_unreachable(f);
        // Inline assembler may read and write any variable (Boriel's asm
        // reads parameters through IX): such functions keep every
        // variable in memory, as in the debug profile.
        if f.has_asm() {
            continue;
        }
        if o.mem2reg {
            mem2reg::run(f);
        }
        if o.simplify {
            simplify::run(f);
        }
        if o.tailrec && o.mem2reg && o.simplify && tailrec::run(f) > 0 {
            simplify::run(f);
        }
        let gvn_rounds = |f: &mut crate::Function| {
            if o.gvn && o.mem2reg {
                for _ in 0..4 {
                    if !gvn::run(f, &sizes) {
                        break;
                    }
                    if o.simplify {
                        simplify::run(f);
                    }
                }
            }
        };
        gvn_rounds(f);
        if o.narrow && narrow::run(f) && o.simplify {
            simplify::run(f);
        }
        if o.phi8 && o.narrow && o.mem2reg && o.simplify {
            let mut any = false;
            for _ in 0..64 {
                if !narrow::phis(f) {
                    break;
                }
                any = true;
                narrow::run(f);
                simplify::run(f);
            }
            if any {
                gvn_rounds(f);
            }
        }
        if o.bytes && o.mem2reg && bytes::run(f) && o.simplify {
            simplify::run(f);
        }
        if o.rotate && rotate::run(f) && o.simplify {
            simplify::run(f);
        }
        if o.idioms && idioms::run(f) && o.simplify {
            simplify::run(f);
        }
        // (With a profile: code that never ran is not unrolled.)
        let cold = o.profile.as_ref().is_some_and(|p| p.func(&f.name) == 0);
        if o.unroll && !o.size && !cold && o.mem2reg && o.simplify && unroll::run(f) {
            simplify::run(f);
            gvn_rounds(f);
            if o.narrow && narrow::run(f) {
                simplify::run(f);
            }
        }
        if o.range && o.simplify && range::run(f) {
            simplify::run(f);
        }
        if o.lsr && o.mem2reg && o.simplify && lsr::run(f) {
            simplify::run(f);
        }
        if o.reverse && o.mem2reg && o.simplify && reverse::run(f) {
            simplify::run(f);
        }
        if o.sink && o.mem2reg {
            sink::run(f);
        }
        if o.chain && o.mem2reg {
            chain::run(f);
        }
        if o.split && o.mem2reg {
            split::run(f);
        }
    }
}
