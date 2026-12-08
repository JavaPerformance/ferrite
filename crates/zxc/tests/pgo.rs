//! Profile-guided optimisation (M7): a profile measured on the emulator
//! steers inlining; the same profile gives the same program; results do
//! not change.

mod common;

use std::sync::Arc;

use common::*;
use zxc::Profile;
use zxc::run::Session;
use zxc_ir::passes::pgo;

const PROG: &str = "volatile unsigned char seed = 3;

static unsigned int bump(unsigned int a, unsigned char b)
{
    return (a ^ b) + (a >> 3);
}

unsigned int main(void)
{
    unsigned int s = 0, k;
    for (k = 0; k < 500; k++) {
        s = bump(s, seed);
    }
    if (s == 12345) {
        s = bump(s, 1);
        s = bump(s, 2);
    }
    return s;
}
";

/// T-states at each address while main runs.
fn measure(b: &zxc::Build) -> (Vec<u64>, u16) {
    let mut s = Session::new(b, None, false);
    let mut t_at = vec![0u64; 65536];
    while !s.done() && s.tstates < 50_000_000 {
        let (pc, t0) = (s.pc() as usize, s.tstates);
        s.step();
        t_at[pc] += s.tstates - t0;
    }
    assert!(s.done());
    let r = s.finish(0);
    (t_at, r.bc)
}

fn build_with(p: Option<&pgo::Profile>) -> zxc::Build {
    let o = zxc::Options { pgo: p.map(|p| Arc::new(p.clone())), ..opts(Profile::Release) };
    zxc::build_c(&[zxc::SourceFile::new("prog.c", PROG)], &[], &|_, _| None, &o).unwrap_or_else(|e| panic!("{e:?}"))
}

/// Without a profile `bump` (small) is inlined at all three calls and
/// left out; with one, only the hot call in the loop is: the two calls on
/// lines that never ran stay calls (code that never runs is not grown).
#[test]
fn hot_calls_inlined_cold_calls_kept() {
    let plain = build_with(None);
    let (t_at, want) = measure(&plain);
    let text = plain.debug.compiler_profile(&t_at);
    let prof = pgo::Profile::parse(&text).unwrap();
    assert!(prof.hot(prof.line("prog.c", 12)), "{text}");
    assert_eq!(prof.line("prog.c", 15), 0, "{text}");
    assert!(plain.debug.functions.iter().all(|f| f.name != "bump"), "inlined everywhere without a profile");

    let guided = build_with(Some(&prof));
    let (_, got) = measure(&guided);
    assert_eq!(got, want);
    assert!(guided.debug.functions.iter().any(|f| f.name == "bump"), "the cold calls keep the function");
    assert!(
        guided.debug.inline_sites.iter().any(|s| s.callee == "bump" && s.line == 12),
        "the hot call is inlined: {:?}",
        guided.debug.inline_sites
    );

    // Deterministic: the same profile, the same program; and the profile
    // survives its text form.
    let again = build_with(Some(&pgo::Profile::parse(&prof.to_text()).unwrap()));
    assert_eq!(again.image(), guided.image());
}
