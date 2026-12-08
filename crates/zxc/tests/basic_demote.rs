//! Float demotion (DESIGN.md section 6, optimisation 10;
//! `crates/zxc-basic/src/demote.rs`): in release builds a FOR loop over a
//! Float counter with whole-number constant bounds runs on an integer and
//! must give, byte for byte, what the Float loop gives.
//!
//! * `demoted_loops_are_identical`: every program below, built for
//!   release with demotion and without it (`--fno-demote`) and for debug,
//!   leaves the same screen, border and variables (all 5 bytes of every
//!   Float); the loops meant to be demoted are (the build converts with
//!   `__zxc_ffromu16`/`__zxc_ffromi16`), the others are not.
//! * `demoted_loops_match_zxbc`: the same programs against zxbc (when
//!   tools/zxbc-oracle.sh installed it).
//! * `demoted_counters_read_right_in_the_debugger`: at every statement
//!   start (the first hits of each line) the release build's debugger
//!   reads every Float variable with the bytes the debug build shows at the
//!   same hit of the same line (or "optimised out", never another value).
//! * `generated_float_loops`: `fuzz::program_demote` programs, demotion on
//!   and off (and zxbc when installed); `zxc differ --release
//!   --fuzz-demote FIRST COUNT DIR` runs more.

use std::collections::HashMap;

use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};
use zxc_debug::{Addr, Type};

/// (name, demoted?, program)
const PROGRAMS: &[(&str, bool, &str)] = &[
    (
        "up",
        true,
        "DIM i, s AS Float
DIM a(20) AS UByte
FOR i = 1 TO 20
    a(i) = i * 3
    s = s + i * 0.5
NEXT i
PRINT i; \" \"; s; \" \"; a(20); \" \"; a(7)
",
    ),
    (
        "down_across_zero",
        true,
        "DIM i, s AS Float
DIM n AS Integer
FOR i = 30 TO -10 STEP -3
    s = s + i
    IF i < 0 THEN n = n + 1
NEXT i
PRINT i; \" \"; s; \" \"; n
",
    ),
    (
        "ends_of_16_bits",
        true,
        "DIM i, j, k, s AS Float
FOR i = 65530 TO 65534
    s = s + i
NEXT i
FOR j = -32768 TO -32760 STEP 2
    s = s + j
NEXT j
FOR k = 32767 TO 32760 STEP -1
    s = s - k
NEXT k
PRINT i; \" \"; j; \" \"; k; \" \"; s
",
    ),
    (
        "nested_graphics",
        true,
        "DIM i, j AS Float
DIM n AS Long
FOR i = 0 TO 7
    FOR j = 0 TO 7
        PLOT i * 8, j * 8 + 100
        n = n + i * j
    NEXT j
    PRINT AT i, 20; i
NEXT i
PRINT AT 10, 0; i; \" \"; j; \" \"; n
",
    ),
    (
        "exits",
        true,
        "DIM i, j, k AS Float
DIM n AS Integer
FOR i = 1 TO 100
    IF i = 37 THEN EXIT FOR
    IF i MOD 2 = 0 THEN CONTINUE FOR
    n = n + 1
NEXT i
FOR j = 1 TO 50
    IF j * j > 300 THEN GOTO done
NEXT j
done:
FOR k = 3 TO 9
NEXT
PRINT i; \" \"; j; \" \"; k; \" \"; n
",
    ),
    (
        "end_inside",
        true,
        "DIM i AS Float
DIM n AS Integer
PRINT \"start\"
FOR i = 5 TO 50 STEP 5
    n = n + i
    IF i = 25 THEN END
NEXT i
PRINT \"not here\"
",
    ),
    (
        "routines",
        true,
        "DIM i, t AS Float
SUB show()
    PRINT i; \" \";
END SUB
FUNCTION twice(x AS Float) AS Float
    RETURN x * 2
END FUNCTION
FOR i = 1 TO 6
    show()
    t = t + twice(i)
NEXT i
PRINT
PRINT i; \" \"; t
",
    ),
    (
        "local_counter",
        true,
        "DIM r AS Float
SUB tri(n AS UByte)
    DIM k AS Float
    FOR k = 1 TO 10
        r = r + k * n
    NEXT k
    PRINT k; \" \"; r
END SUB
tri(2)
tri(3)
",
    ),
    (
        "uses",
        true,
        "DIM i, f, g AS Float
DIM l AS Long
DIM s AS String
FOR i = -3 TO 3
    l = l + (-i) * 7 + INT(i / 2) + ABS(i - 5) + SGN(i - 1) + CAST(UByte, i + 3)
    IF i <> 0 THEN l = l + 1000
    IF i >= 0 AND i <= 1 THEN l = l + 100000
    f = f + i * i * i - i
    g = i * 2 + 1
    s = s + STR$(i)
NEXT i
PRINT l; \" \"; f; \" \"; g; \" \"; s; \" \"; i
",
    ),
    (
        // Not against zxbc (ZXBC_DIFFERS).
        "truth",
        true,
        "DIM i AS Float
DIM l AS Long
FOR i = -3 TO 3
    IF i THEN l = l + 1000
    IF NOT i THEN l = l + 1
    PRINT i AND 1;
NEXT i
PRINT
PRINT l
",
    ),
    (
        "refused",
        false,
        "DIM i, j, k, h AS Float
DIM l AS Long
FOR i = 1 TO 4 STEP 0.5
    l = l + i
NEXT i
FOR j = 1 TO 5
    j = j + 0.25
NEXT j
FOR k = 0 TO 65535 STEP 4096
    l = l + 1
NEXT k
FOR h = 1 TO 3
    l = l + PEEK(@h)
NEXT h
PRINT i; \" \"; j; \" \"; k; \" \"; h; \" \"; l
",
    ),
    (
        "gosub",
        true,
        "DIM i, j AS Float
FOR i = 1 TO 3
    GOSUB inner
NEXT i
PRINT i; \" \"; j
END
inner:
FOR j = 1 TO 4
    PRINT j;
NEXT j
PRINT
RETURN
",
    ),
    (
        "untyped_dim_bare_next",
        true,
        "DIM n
FOR n = 10 TO 1 STEP -1
    PRINT n; \" \";
NEXT
PRINT
PRINT n
",
    ),
    (
        "again_and_never",
        true,
        "DIM i AS Float
CONST S AS Integer = 7
FOR i = 1 TO 3
NEXT i
PRINT i
FOR i = 5 TO 1
NEXT i
PRINT i
FOR i = 0 TO 70 STEP S
    PRINT i; \" \";
NEXT i
PRINT
PRINT i
",
    ),
];

/// Programs zxbc 1.19.0 runs differently: `IF f THEN` with a Float `f`
/// does not test `f` (`DIM e AS Float = 0: IF e THEN ...` takes the
/// THEN; in `FOR i = -3 TO 3`, 1 and 2 read as false). zxc's builds
/// (demoted, not demoted, debug) agree with one another and with BASIC.
const ZXBC_DIFFERS: &[&str] = &["truth"];

fn opts(profile: Profile, demote: bool) -> Options {
    let opt = if demote { zxc::Opt::all() } else { zxc::Opt::all().without("demote") };
    Options { profile, opt, ..Options::default() }
}

/// Did the build demote a loop? (Only a demoted counter's bytes are
/// written by the 16-bit conversions.)
fn demoted(b: &Build) -> bool {
    b.module.externs.iter().any(|e| e.name == "__zxc_ffromu16" || e.name == "__zxc_ffromi16")
}

#[test]
fn demoted_loops_are_identical() {
    let mut failures = Vec::new();
    for (name, want, src) in PROGRAMS {
        let (on, b) = zxc::differ::ours(src, &opts(Profile::Release, true)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let (off, b_off) = zxc::differ::ours(src, &opts(Profile::Release, false)).unwrap();
        let (dbg, _) = zxc::differ::ours(src, &opts(Profile::Debug, true)).unwrap();
        if demoted(&b) != *want {
            failures.push(format!("{name}: demoted {}, expected {want}", demoted(&b)));
        }
        assert!(!demoted(&b_off), "{name}: demoted with --fno-demote");
        for (what, o) in [("release without demotion", &off), ("debug", &dbg)] {
            if !on.returned || !o.returned {
                failures.push(format!("{name}: did not finish"));
            }
            if on.screen != o.screen || on.border != o.border {
                failures.push(format!("{name}: the screen differs from the {what} build:\n{}---\n{}", on.text, o.text));
            }
            if on.vars != o.vars {
                failures.push(format!("{name}: variables differ from the {what} build:\n{:02X?}\n{:02X?}", on.vars, o.vars));
            }
        }
        // Demotion is faster.
        if *want && on.tstates >= off.tstates {
            failures.push(format!("{name}: {} T-states demoted, {} without", on.tstates, off.tstates));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn demoted_loops_match_zxbc() {
    if zxc::zxbc::find().is_none() {
        eprintln!("zxbc not installed (tools/zxbc-oracle.sh): skipped");
        return;
    }
    let mut failures = Vec::new();
    for (name, _, src) in PROGRAMS.iter().filter(|p| !ZXBC_DIFFERS.contains(&p.0)) {
        match zxc::differ::compare(src, &opts(Profile::Release, true)) {
            Ok(zxc::differ::Verdict::Same(_)) => {}
            Ok(v) => failures.push(format!("{name}: {v:?}")),
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// (statement, hit) -> (Float variable, bytes or None when optimised out)
type Trace = (HashMap<((u32, u32), u32), Vec<(String, Option<Vec<u8>>)>>, HashMap<(u32, u32), u32>);

/// Run a build, reading every visible Float variable at the first hits
/// of every statement (as `stepping.rs` does for integers).
fn trace(b: &Build) -> Trace {
    let d = &b.debug;
    let mut stmts: HashMap<u16, (u32, u32)> = HashMap::new();
    for r in d.lines.iter().filter(|r| r.is_stmt() && d.files[r.file as usize].path == "main.bas") {
        stmts.insert(r.start.addr, (r.line, r.col));
    }
    let (mut vals, mut hits) = (HashMap::new(), HashMap::new());
    let mut s = Session::new(b, None, true);
    let mut last = None;
    while !s.done() && s.steps < 2_000_000 {
        s.step();
        let pc = s.pc();
        let Some(&line) = stmts.get(&pc) else {
            last = None;
            continue;
        };
        if last == Some(pc) {
            continue;
        }
        last = Some(pc);
        let k = hits.entry(line).or_insert(0u32);
        let hit = *k;
        *k += 1;
        if hit >= 40 {
            continue;
        }
        let regs = s.regs();
        let mem = |a: u16| s.machine.peek(a);
        let mut seen: Vec<String> = Vec::new();
        let mut row = Vec::new();
        for (v, _) in d.visible_variables(Addr::flat(pc)) {
            let var = &d.variables[v as usize];
            if seen.contains(&var.name) || d.types.get(var.ty as usize) != Some(&Type::Float) {
                continue;
            }
            seen.push(var.name.clone());
            row.push((var.name.clone(), d.read_variable(v, &regs, &mem)));
        }
        vals.insert((line, hit), row);
    }
    (vals, hits)
}

#[test]
fn demoted_counters_read_right_in_the_debugger() {
    let (mut compared, mut out) = (0u64, 0u64);
    let mut wrong = Vec::new();
    for (name, _, src) in PROGRAMS.iter().filter(|p| p.1) {
        let file = [SourceFile::new("main.bas", src)];
        let build = |o: &Options| zxc::build_basic(&file, &[], &|_, _| None, o).unwrap();
        let rel = build(&opts(Profile::Release, true));
        assert!(demoted(&rel), "{name}: not demoted");
        let dbg = build(&opts(Profile::Debug, true));
        let (a, ah) = trace(&dbg);
        let (b, bh) = trace(&rel);
        for ((line, hit), row) in &b {
            if ah.get(line) != bh.get(line) {
                continue;
            }
            let Some(w) = a.get(&(*line, *hit)) else { continue };
            for (var, got) in row {
                let Some((_, Some(w))) = w.iter().find(|(n, _)| n == var) else { continue };
                match got {
                    None => out += 1,
                    Some(g) if g == w => compared += 1,
                    Some(g) => wrong.push(format!("{name}: line {}:{} hit {hit}: {var} = {g:02X?} in release, {w:02X?} in debug", line.0, line.1)),
                }
            }
        }
    }
    println!("demoted programs: {compared} Float values compared, {out} optimised out");
    assert!(compared > 500, "only {compared} values compared");
    assert!(wrong.is_empty(), "wrong values in release builds:\n{}", wrong.join("\n"));
}

#[test]
fn generated_float_loops() {
    let oracle = zxc::zxbc::find().is_some();
    let mut failures = Vec::new();
    let mut demoted_n = 0;
    for seed in 0..40 {
        let p = zxc_basic::fuzz::program_demote(seed);
        let Ok((on, b)) = zxc::differ::ours(&p, &opts(Profile::Release, true)) else {
            failures.push(format!("seed {seed}: does not build:\n{p}"));
            continue;
        };
        demoted_n += demoted(&b) as u32;
        let (off, _) = zxc::differ::ours(&p, &opts(Profile::Release, false)).unwrap();
        if on.screen != off.screen || on.vars != off.vars || on.border != off.border || on.returned != off.returned {
            failures.push(format!("seed {seed}: demotion changes the result:\n{p}\n{}---\n{}", on.text, off.text));
        }
        if oracle && seed < 12 {
            match zxc::differ::compare(&p, &opts(Profile::Release, true)) {
                Ok(zxc::differ::Verdict::Same(_) | zxc::differ::Verdict::OracleFailed(_)) => {}
                Ok(v) => failures.push(format!("seed {seed}: {v:?}")),
                Err(e) => failures.push(format!("seed {seed}:\n{p}\n{e}")),
            }
        }
    }
    println!("{demoted_n} of 40 generated programs demote a loop");
    assert!(demoted_n >= 20, "only {demoted_n} of 40 programs demote a loop");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
