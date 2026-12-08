//! M11: compact code for cold functions, opt-in (DESIGN.md "M11
//! decisions"): which functions the outliner (`zxc_z80::outline`) may
//! work on, and its placement groups.
//!
//! * `[compile] compact = "cold"` (`ZXC_NEXT_EXTRA=outline-cold`): the
//!   cold functions only. Cold are functions marked so (C
//!   `__attribute__((cold))` / `__cold`, BASIC `#pragma zxc_cold`), those
//!   under 0.5 % of a stored profile's time (`[compile] profile`), those
//!   named in `ZXC_COLD=a,b` (a development aid: IR names), and functions
//!   that only cold functions call.
//! * `compact = "all"` (`ZXC_NEXT_EXTRA=outline`): every function; with a
//!   stored profile only the code of source lines under 0.01 % of its
//!   time (`ZXC_COMPACT_HOT=n`: n per ten thousand; measured on
//!   Glimmerwood 2, 0.05 % already costs 1.6 % of the update), and
//!   compiler code (no line) of functions under 0.5 %.
//! * The profile is `[compile] profile` (PGO), or `ZXC_COMPACT_PROFILE=
//!   file` for compact code only (a development aid: PGO's other
//!   decisions unchanged).
//!
//! Release builds only; `"off"` (the default) leaves the output byte for
//! byte as it was.

use crate::{Options, Profile};
use zxc_ir::Module;

/// `[compile] compact`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Compact {
    #[default]
    Off,
    Cold,
    All,
}

impl Compact {
    pub fn parse(s: &str) -> Option<Compact> {
        match s.to_ascii_lowercase().as_str() {
            "off" | "none" | "no" => Some(Compact::Off),
            "cold" => Some(Compact::Cold),
            "all" | "outline" => Some(Compact::All),
            _ => None,
        }
    }

    /// The mode of a build: the option, or `ZXC_NEXT_EXTRA`'s `outline`
    /// (all) or `outline-cold`; release builds only.
    pub fn of(o: &Options) -> Compact {
        if o.profile != Profile::Release {
            return Compact::Off;
        }
        let extra = std::env::var("ZXC_NEXT_EXTRA").unwrap_or_default();
        let has = |n: &str| extra.split(',').any(|e| e.trim() == n);
        if has("outline") {
            Compact::All
        } else if has("outline-cold") {
            Compact::Cold
        } else {
            o.compact
        }
    }
}

/// Functions under this share of a stored profile's time are cold (per
/// mille, as the inliner's hot call sites).
const COLD_PER_MILLE: u64 = zxc_ir::passes::pgo::HOT_PER_MILLE;

/// The profile compact code follows: `ZXC_COMPACT_PROFILE`, else PGO's.
fn profile(o: &Options) -> Option<std::sync::Arc<zxc_ir::passes::pgo::Profile>> {
    if let Some(p) = std::env::var_os("ZXC_COMPACT_PROFILE") {
        let t = std::fs::read_to_string(&p).unwrap_or_default();
        return zxc_ir::passes::pgo::Profile::parse(&t).ok().map(std::sync::Arc::new);
    }
    o.pgo.clone()
}

/// The cold functions of `m` (module order).
pub fn cold(m: &Module, o: &Options) -> Vec<bool> {
    let pgo = profile(o);
    let named: Vec<String> = std::env::var("ZXC_COLD").unwrap_or_default().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let hot_profile = |name: &str| -> Option<bool> {
        let p = pgo.as_ref()?;
        let t = p.funcs.get(name).copied().unwrap_or(0);
        Some(t * 1000 >= p.total.max(1) * COLD_PER_MILLE)
    };
    let mut cold: Vec<bool> =
        m.functions.iter().map(|f| f.attrs.cold || named.contains(&f.name) || hot_profile(&f.name) == Some(false)).collect();
    // Callees that only cold functions call.
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let n = m.functions.len();
    let mut callers: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (k, cs) in cg.callees.iter().enumerate() {
        for &c in cs {
            callers[c].push(k);
        }
    }
    loop {
        let mut changed = false;
        for k in 0..n {
            if !cold[k]
                && !cg.address_taken[k]
                && !m.functions[k].attrs.interrupt
                && hot_profile(&m.functions[k].name) != Some(true)
                && !callers[k].is_empty()
                && callers[k].iter().all(|&c| c != k && cold[c])
            {
                cold[k] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    cold
}

/// Outline the chosen functions' code in `out` (nothing when the build's
/// mode is `Off`).
pub fn apply(m: &Module, o: &Options, out: &mut zxc_z80::Output) -> Option<zxc_z80::outline::Stats> {
    let mode = Compact::of(o);
    if mode == Compact::Off {
        return None;
    }
    let pgo = profile(o);
    let eligible = match mode {
        Compact::Cold => cold(m, o),
        _ => vec![true; m.functions.len()],
    };
    // `all` with a profile: hot source lines stay as they are.
    let mut line_ok = Vec::new();
    if mode == Compact::All
        && let Some(p) = &pgo
    {
        let per_10k: u64 = std::env::var("ZXC_COMPACT_HOT").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        let total = p.total.max(1);
        let mut cur: Option<usize> = None;
        for l in &out.code {
            for e in &l.events {
                if let zxc_z80::Event::FuncStart(f) = e {
                    cur = Some(*f);
                }
            }
            let ok = if l.loc.is_none() {
                cur.is_none_or(|f| p.func(&m.functions[f].name) * 1000 < total * zxc_ir::passes::pgo::HOT_PER_MILLE)
            } else {
                let path = m.files.get(l.loc.file as usize).map_or("", |f| f.path.as_str());
                p.line(path, l.loc.line) * 10_000 < total * per_10k
            };
            line_ok.push(ok);
            if l.events.iter().any(|e| matches!(e, zxc_z80::Event::FuncEnd(_))) {
                cur = None;
            }
        }
    }
    // Placement groups: the bank of a banked function, else main memory.
    let group = m
        .functions
        .iter()
        .map(|f| match o.banks.fixed.as_ref().and_then(|p| p.functions.get(&f.name)) {
            Some(b) => format!("bank{b}"),
            None if f.attrs.section.starts_with("bank") => f.attrs.section.clone(),
            None => String::new(),
        })
        .collect();
    let avoid = m.functions.iter().map(|f| f.symbol.clone()).collect();
    let keep_statements = std::env::var("ZXC_OUTLINE_STMT").is_ok_and(|v| v == "1");
    let sel = zxc_z80::outline::Select { eligible, group, avoid, keep_statements, line_ok };
    let stats = zxc_z80::outline::run(&mut out.code, &sel);
    if std::env::var_os("ZXC_OUTLINE_TRACE").is_some() {
        eprintln!("outline ({mode:?}): {} stubs, {} sites, {} bytes saved", stats.stubs, stats.sites, stats.saved);
    }
    Some(stats)
}
