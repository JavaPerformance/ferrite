//! BASIC differential runs: the same program built by zxc and by the
//! development zxbc, both run on a headless 48K as from `RANDOMIZE USR`
//! (interrupts on), compared on the final screen (6912 bytes), the border
//! and the named variables (DESIGN.md section 9, "BASIC differential").

use crate::run::{Session, screen_text};
use crate::zxbc::{self, ZxbcOptions};
use crate::{Options, SourceFile};

/// What a run left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub screen: Vec<u8>,
    pub border: u8,
    pub returned: bool,
    /// (name, bytes) of the program's global variables.
    pub vars: Vec<(String, Vec<u8>)>,
    pub text: String,
    pub tstates: u64,
}

/// T-states a test program may take (20 s of Spectrum time).
pub const MAX_T: u64 = 3_500_000 * 20;

/// How to read a variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `n` bytes at its address.
    Bytes(u16),
    /// A String: the handle's contents (`[length:u16][bytes]`, 0 = "").
    Str,
    /// An array of `n` bytes: zxbc's symbol is a descriptor whose second
    /// word points at the elements (observed in its memory); ours is the
    /// elements.
    Array(u16),
    /// An array of Strings (`n` elements).
    StrArray(u16),
}

fn read_var(m: &zx::Machine, a: u16, k: Kind, zxbc: bool) -> Vec<u8> {
    let w16 = |a: u16| m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8;
    match k {
        Kind::Bytes(w) => (0..w).map(|i| m.peek(a.wrapping_add(i))).collect(),
        Kind::Str => read_str(m, w16(a)),
        Kind::Array(w) => {
            let d = if zxbc { w16(a.wrapping_add(2)) } else { a };
            (0..w).map(|i| m.peek(d.wrapping_add(i))).collect()
        }
        Kind::StrArray(n) => {
            let d = if zxbc { w16(a.wrapping_add(2)) } else { a };
            let mut v = Vec::new();
            for i in 0..n {
                v.extend(read_str(m, w16(d.wrapping_add(2 * i))));
                v.push(0xFF);
            }
            v
        }
    }
}

fn read_str(m: &zx::Machine, h: u16) -> Vec<u8> {
    if h == 0 {
        return Vec::new();
    }
    let n = m.peek(h) as u16 | (m.peek(h.wrapping_add(1)) as u16) << 8;
    (0..n.min(1024)).map(|i| m.peek(h.wrapping_add(2 + i))).collect()
}

fn outcome(r: crate::run::Run, vars: &[(String, u16, Kind)], zxbc: bool) -> Outcome {
    let m = &r.machine;
    Outcome {
        screen: (0x4000..0x5B00u32).map(|a| m.peek(a as u16)).collect(),
        border: m.border(),
        returned: r.returned,
        vars: vars.iter().map(|(n, a, k)| (n.clone(), read_var(m, *a, *k, zxbc))).collect(),
        text: screen_text(m),
        tstates: r.tstates,
    }
}

/// The global variables of a zxc build: (name, address, kind) of every
/// BASIC global with debug info.
pub fn globals(b: &crate::Build) -> Vec<(String, u16, Kind)> {
    use zxc_ir::DbgType;
    let mut v = Vec::new();
    for g in &b.module.globals {
        let Some((ty, _)) = g.dbg else { continue };
        if g.external || !g.symbol.starts_with('_') {
            continue;
        }
        let k = match b.module.types.get(ty as usize) {
            Some(DbgType::BasicString) => Kind::Str,
            Some(DbgType::Array { elem, .. }) => {
                if b.module.types.get(*elem as usize) == Some(&DbgType::BasicString) {
                    Kind::StrArray(g.size / 2)
                } else {
                    Kind::Array(g.size)
                }
            }
            _ => Kind::Bytes(g.size),
        };
        if let Some(a) = b.symbol(&g.symbol) {
            v.push((g.symbol[1..].to_string(), a, k));
        }
    }
    v
}

/// Build and run with zxc.
pub fn ours(src: &str, o: &Options) -> Result<(Outcome, crate::Build), Vec<String>> {
    let b = crate::build_basic(&[SourceFile::new("main.bas", src)], &[], &|_, _| None, o)?;
    let vars = globals(&b);
    let r = Session::new(&b, None, true).finish(MAX_T);
    Ok((outcome(r, &vars, false), b))
}

/// Build and run with zxbc (`None` when it is not installed); `vars`:
/// (name, bytes) to read through its map.
pub fn theirs(src: &str, vars: &[(String, Kind)], o: &ZxbcOptions) -> Option<Result<Outcome, String>> {
    let z = zxbc::find()?;
    Some((|| {
        let out = zxbc::compile(&z, &[("main.bas".into(), src.into())], o)?;
        let vs: Vec<(String, u16, Kind)> =
            vars.iter().filter_map(|(n, k)| out.symbol(&format!("_{n}")).map(|a| (n.clone(), a, *k))).collect();
        let r = Session::from_image(&out.image(), out.org, true).finish(MAX_T);
        Ok(outcome(r, &vs, true))
    })())
}

/// The verdict on one program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Identical; what was compared.
    Same(String),
    /// zxbc is not installed.
    NoOracle,
    /// zxbc itself failed (an internal error, not a diagnostic): the
    /// program says nothing about zxc.
    OracleFailed(String),
}

/// Compare a program's runs: `Err(why)` when they differ or zxc fails.
pub fn compare(src: &str, o: &Options) -> Result<Verdict, String> {
    match compare_inner(src, o) {
        Ok(None) => Ok(Verdict::NoOracle),
        Ok(Some(r)) => Ok(Verdict::Same(r)),
        Err(e) if e.starts_with("zxbc: ") && e.contains("Error:") && !e.contains("error:") => Ok(Verdict::OracleFailed(e)),
        Err(e) => Err(e),
    }
}

fn compare_inner(src: &str, o: &Options) -> Result<Option<String>, String> {
    let (a, b) = ours(src, o).map_err(|e| format!("zxc: {}", e.join("\n")))?;
    let names: Vec<(String, Kind)> = globals(&b).into_iter().map(|(n, _, k)| (n, k)).collect();
    let zo = ZxbcOptions {
        array_base: o.basic.array_base,
        string_base: o.basic.string_base,
        ignore_case: o.basic.ignore_case,
        explicit: o.basic.explicit,
        strict: o.basic.strict,
        ..ZxbcOptions::default()
    };
    let Some(t) = theirs(src, &names, &zo) else { return Ok(None) };
    // zxbc's own failures: the last line (its message).
    let t = t.map_err(|e| format!("zxbc: {}", e.lines().last().unwrap_or("")))?;
    let mut why = Vec::new();
    if !a.returned && !t.returned {
        why.push(format!("neither run returned within {MAX_T} T-states: the program does not finish"));
    }
    if a.returned != t.returned {
        why.push(format!("returned: zxc {} zxbc {}", a.returned, t.returned));
    }
    if a.screen[..6144] != t.screen[..6144] || a.text != t.text {
        why.push(format!("screen differs:\n--- zxc\n{}--- zxbc\n{}", a.text, t.text));
    }
    if a.screen[6144..] != t.screen[6144..] {
        let k = (6144..6912).find(|&i| a.screen[i] != t.screen[i]).unwrap();
        why.push(format!("attributes differ from row {} col {}: zxc {:02X} zxbc {:02X}", (k - 6144) / 32, k % 32, a.screen[k], t.screen[k]));
    }
    if a.border != t.border {
        why.push(format!("border: zxc {} zxbc {}", a.border, t.border));
    }
    // `' differ: ignore a, b`: variables that legitimately differ (RND's
    // values: zxc's generator is not zxbc's).
    let ignored: Vec<String> = src
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix('\'')?.trim().strip_prefix("differ: ignore"))
        .flat_map(|r| r.split(',').map(|n| n.trim().to_ascii_lowercase()).collect::<Vec<_>>())
        .collect();
    let mut compared = 0;
    for (n, v) in &t.vars {
        if ignored.contains(&n.to_ascii_lowercase()) {
            continue;
        }
        let Some((_, mine)) = a.vars.iter().find(|(m, _)| m == n) else { continue };
        compared += 1;
        if mine != v {
            why.push(format!("{n}: zxc {mine:02X?} zxbc {v:02X?}"));
        }
    }
    if why.is_empty() {
        Ok(Some(format!("screen, border and {compared} variables match ({} T zxc, {} T zxbc)", a.tstates, t.tstates)))
    } else {
        Err(why.join("\n"))
    }
}
