//! The benchmark suite (DESIGN.md section 6): C and typed BASIC programs
//! in `bench/c` and `bench/bas`, hand-written assembler references in
//! `bench/asm` and Sinclair BASIC versions of the classic BM1-BM8 in
//! `bench/sinclair`. Every program brackets its kernel with `POKE
//! 23728,1` and `POKE 23728,2`; the T-states between the two writes
//! (interrupts off, so they are the code's own) are its time.
//!
//! * `benchmark_against_baseline` (`cargo test -p zxc --release --test
//!   bench`): zxc's release build of every program, checked against its
//!   `expect:` line, against `bench/baseline.txt` (more than 1% slower or
//!   2% bigger fails; `ZXC_BLESS=1` re-blesses) and compared with the M1
//!   baseline (`bench/m1.txt`, frozen) and the references. `ZXC_ABLATE=1`
//!   also prints what switching off each optimisation costs.
//! * `scoreboard` (ignored: needs zxbc, about a minute): zxbc 1.19.0 at
//!   -O2 and -O3 on the BASIC programs, the ROM's interpreter on the
//!   Sinclair versions, and the published-style figure (seconds at
//!   3.5 MHz with the ROM's interrupt running); writes
//!   `bench/scoreboard.txt`.
//! * `debug_quality`: the two debug-quality numbers of section 6 over
//!   the suite's release builds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use zxc::run::Session;
use zxc::{Options, Profile, SourceFile};

mod common;

/// The marker byte (an address the 48K ROM leaves alone).
const MARK: u16 = 23728;
/// Longest run allowed (the ROM's BM7 takes about 80 s of Spectrum time).
const MAX_T: u64 = 3_500_000 * 200;

fn bench_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("bench")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lang {
    C,
    Basic,
    Asm,
    Sinclair,
}

#[derive(Clone, Debug)]
struct Prog {
    /// `c/sieve`, `bas/bm1`, ...
    name: String,
    lang: Lang,
    text: String,
    /// The result (C, asm: main's value) or the start of a screen line
    /// (BASIC).
    expect: Option<String>,
    /// Not compiled yet (a feature of a later milestone).
    pending: Option<String>,
    /// A C program written with the hand-written reference's algorithm
    /// (`twin: blit`): the C program of that name against this one is
    /// the algorithm's share of the gap to the asm, this one against the
    /// asm the compiler's.
    twin: Option<String>,
}

fn header(text: &str, key: &str) -> Option<String> {
    text.lines().take(12).find_map(|l| {
        let l = l.trim_start_matches(['/', '\'', ';', ' ']);
        let l = l.strip_prefix("REM ").unwrap_or(l);
        l.strip_prefix(key).map(|x| x.trim().to_string())
    })
}

fn programs(dir: &str, lang: Lang) -> Vec<Prog> {
    let ext = match lang {
        Lang::C => "c",
        Lang::Asm => "asm",
        _ => "bas",
    };
    let mut v: Vec<Prog> = std::fs::read_dir(bench_dir().join(dir))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == ext))
        .map(|e| {
            let text = std::fs::read_to_string(e.path()).unwrap();
            let stem = e.path().file_stem().unwrap().to_string_lossy().into_owned();
            Prog { name: format!("{dir}/{stem}"), lang, expect: header(&text, "expect:"), pending: header(&text, "pending:"), twin: header(&text, "twin:"), text }
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// The suite zxc is measured on: C and typed BASIC.
fn suite() -> Vec<Prog> {
    let mut v = programs("c", Lang::C);
    v.extend(programs("bas", Lang::Basic));
    v
}

/// Release; `ZXC_OFF=a,b` switches optimisations off (experiments).
fn opts() -> Options {
    let mut opt = zxc::Opt::all();
    if let Ok(off) = std::env::var("ZXC_OFF") {
        for n in off.split(',').filter(|n| !n.is_empty()) {
            opt = opt.without(n);
        }
    }
    Options { profile: Profile::Release, opt, ..Default::default() }
}

fn build(p: &Prog, o: &Options) -> Result<zxc::Build, Vec<String>> {
    let file = p.name.rsplit('/').next().unwrap();
    match p.lang {
        Lang::C => zxc::build_c(&[SourceFile::new(&format!("{file}.c"), &p.text)], &[], &|_, _| None, o),
        Lang::Basic => zxc::build_basic(&[SourceFile::new(&format!("{file}.bas"), &p.text)], &[], &|_, _| None, o),
        Lang::Asm => zxc::build_asm(&[SourceFile::new(&format!("{file}.asm"), &p.text)], o),
        Lang::Sinclair => Err(vec!["Sinclair BASIC runs on the ROM".into()]),
    }
}

/// Compiled code bytes (the runtime and hand-written code not counted).
fn code_bytes(b: &zxc::Build) -> u64 {
    b.debug.functions.iter().filter(|f| !f.skip).map(|f| f.ranges.iter().map(|r| r.1 as u64).sum::<u64>()).sum()
}

/// What a marked run gave.
struct Timed {
    /// T-states between the two marker writes.
    t: u64,
    machine: Box<zx::Machine>,
    /// BC at the end (main's value through the start-up; USR's value).
    bc: u16,
}

/// Run a session to its end, timing the marked part; with `di_at_mark`
/// interrupts go off once the kernel starts.
fn time_session(mut s: Session, di_at_mark: bool) -> Result<Timed, String> {
    s.machine.poke(MARK, 0);
    let (mut t0, mut t1) = (None, None);
    while !s.done() && s.tstates < MAX_T {
        s.step();
        let m = s.machine.peek(MARK);
        if t0.is_none() && m == 1 {
            t0 = Some(s.tstates);
            if di_at_mark {
                let c = s.machine.cpu_mut();
                c.iff1 = false;
                c.iff2 = false;
            }
        } else if t0.is_some() && t1.is_none() && m == 2 {
            t1 = Some(s.tstates);
        }
    }
    if !s.done() {
        return Err(format!("did not return (PC {:04X})", s.pc()));
    }
    let (Some(a), Some(b)) = (t0, t1) else { return Err("the markers were not both written".into()) };
    let bc = s.machine.cpu().bc;
    Ok(Timed { t: b - a, machine: s.machine, bc })
}

/// Check a run's result against the program's `expect:`.
fn check(p: &Prog, r: &Timed) -> Result<(), String> {
    let Some(e) = &p.expect else { return Ok(()) };
    match p.lang {
        Lang::C | Lang::Asm => {
            if r.bc.to_string() != *e {
                return Err(format!("result {}, expected {e}", r.bc));
            }
        }
        _ => {
            let text = zxc::run::screen_text(&r.machine);
            if !text.lines().any(|l| l.starts_with(e.as_str())) {
                return Err(format!("no screen line starts with {e:?}:\n{text}"));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    t: u64,
    bytes: u64,
}

/// zxc's release build of a program: its time and code size.
fn measure(p: &Prog, o: &Options) -> Result<Row, String> {
    let b = build(p, o).map_err(|e| e.join("\n"))?;
    let entry = if p.lang == Lang::Asm { b.symbol("start") } else { None };
    let r = time_session(Session::new(&b, entry, false), false)?;
    check(p, &r)?;
    Ok(Row { t: r.t, bytes: if p.lang == Lang::Asm { 0 } else { code_bytes(&b) } })
}

fn parse(text: &str) -> BTreeMap<String, Row> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let n = |i: usize| w.get(i)?.parse::<u64>().ok();
            Some((w[0].to_string(), Row { t: n(1)?, bytes: n(2)? }))
        })
        .collect()
}

fn format(rows: &BTreeMap<String, Row>, title: &str) -> String {
    let mut s = format!(
        "# {title}\n# The benchmark suite (crates/zxc/tests/bench.rs): T-states between the\n\
         # two marker writes on the 48K, interrupts off; zxc release builds.\n\
         # program            T-states  code-bytes\n"
    );
    for (k, r) in rows {
        s += &format!("{k:<20} {:>10} {:>6}\n", r.t, r.bytes);
    }
    s
}

fn geomean(v: &[f64]) -> f64 {
    if v.is_empty() {
        return 1.0;
    }
    (v.iter().map(|x| x.ln()).sum::<f64>() / v.len() as f64).exp()
}

fn measure_suite(o: &Options) -> (BTreeMap<String, Row>, Vec<String>) {
    let mut rows = BTreeMap::new();
    let mut errors = Vec::new();
    for p in suite() {
        if p.pending.is_some() {
            continue;
        }
        match measure(&p, o) {
            Ok(r) => {
                rows.insert(p.name.clone(), r);
            }
            Err(e) => errors.push(format!("{}: {e}", p.name)),
        }
    }
    (rows, errors)
}

fn read_rows(file: &str) -> BTreeMap<String, Row> {
    parse(&std::fs::read_to_string(bench_dir().join(file)).unwrap_or_default())
}

#[test]
fn benchmark_against_baseline() {
    let (now, errors) = measure_suite(&opts());
    assert!(errors.is_empty(), "benchmarks failed:\n{}", errors.join("\n"));
    let bless = std::env::var_os("ZXC_BLESS").is_some();
    if bless {
        std::fs::write(bench_dir().join("baseline.txt"), format(&now, "zxc benchmark baseline")).unwrap();
        println!("baseline written");
    }
    if !bench_dir().join("m1.txt").exists() {
        std::fs::write(bench_dir().join("m1.txt"), format(&now, "The M1 baseline (frozen: the code generator before M3)")).unwrap();
    }
    let base = read_rows("baseline.txt");
    let m1 = read_rows("m1.txt");
    let refs = read_rows("scoreboard.txt");
    // asm references.
    let mut asm = BTreeMap::new();
    for p in programs("asm", Lang::Asm) {
        let r = measure(&p, &opts()).unwrap_or_else(|e| panic!("{}: {e}", p.name));
        asm.insert(p.name.trim_start_matches("asm/").to_string(), r.t);
    }
    // C twins written with the asm's algorithm (`twin: NAME`).
    let twins: BTreeMap<String, String> = suite().into_iter().filter_map(|p| Some((p.name.clone(), p.twin?))).collect();
    let mut worse = Vec::new();
    let mut speed = Vec::new();
    println!("{:<16} {:>10} {:>10} {:>6} {:>7} {:>7}  vs", "program", "T-states", "M1", "x M1", "bytes", "M1");
    for (k, r) in &now {
        if let Some(b) = base.get(k)
            && !bless
        {
            if r.t * 100 > b.t * 101 {
                worse.push(format!("{k}: {} T-states, baseline {}", r.t, b.t));
            }
            if r.bytes * 100 > b.bytes * 102 {
                worse.push(format!("{k}: {} code bytes, baseline {}", r.bytes, b.bytes));
            }
        }
        let m = m1.get(k);
        let x = m.map_or(1.0, |m| m.t as f64 / r.t as f64);
        if m.is_some() {
            speed.push(x);
        }
        let short = k.rsplit('/').next().unwrap();
        let mut vs = String::new();
        if k.starts_with("c/")
            && let Some(a) = asm.get(short)
        {
            vs += &format!(" asm {:.2}x", r.t as f64 / *a as f64);
        }
        if let Some(t) = twins.get(k)
            && let Some(a) = asm.get(t.as_str())
        {
            vs += &format!(" asm/{t} {:.2}x", r.t as f64 / *a as f64);
        }
        if let Some(z) = refs.get(&format!("zxbc2/{short}")).filter(|_| k.starts_with("bas/")) {
            vs += &format!(" zxbc-O2 {:.2}x", r.t as f64 / z.t as f64);
        }
        println!(
            "{k:<16} {:>10} {:>10} {x:>6.2} {:>7} {:>7} {vs}",
            r.t,
            m.map_or(0, |m| m.t),
            r.bytes,
            m.map_or(0, |m| m.bytes)
        );
    }
    println!("geometric mean speed-up over M1: {:.3}x ({} programs)", geomean(&speed), speed.len());
    for l in twin_split(&now, &asm, &twins) {
        println!("{l}");
    }
    for p in suite().iter().filter(|p| p.pending.is_some()) {
        println!("{}: pending ({})", p.name, p.pending.as_deref().unwrap());
    }
    if std::env::var_os("ZXC_ABLATE").is_some() {
        ablate(&now);
    }
    // (the baseline is the default compiler's, `--next` on since M9: a
    // ZXC_NEXT=0 run only prints the table)
    if std::env::var("ZXC_NEXT").as_deref() == Ok("0") {
        return;
    }
    assert!(worse.is_empty(), "slower or bigger than bench/baseline.txt (ZXC_BLESS=1 re-blesses):\n{}", worse.join("\n"));
}

/// The gap between a C program and its hand-written reference split in
/// two with the C twin that uses the reference's algorithm: c/NAME over
/// the twin is the algorithm, the twin over asm/NAME the compiler (the
/// two multiply to the whole gap; the shares are of its logarithm).
fn twin_split(now: &BTreeMap<String, Row>, asm: &BTreeMap<String, u64>, twins: &BTreeMap<String, String>) -> Vec<String> {
    let mut out = Vec::new();
    for (k, t) in twins {
        let (Some(tw), Some(orig), Some(a)) = (now.get(k), now.get(&format!("c/{t}")), asm.get(t.as_str())) else { continue };
        let whole = orig.t as f64 / *a as f64;
        let alg = orig.t as f64 / tw.t as f64;
        let comp = tw.t as f64 / *a as f64;
        let share = |x: f64| if whole > 1.0 { 100.0 * x.ln() / whole.ln() } else { 0.0 };
        out.push(format!(
            "{t}: c/{t} is {whole:.2}x asm/{t} = the algorithm {alg:.2}x (c/{t} over {k}, {:.0} % of the gap) times the compiler {comp:.2}x ({k} over asm/{t}, {:.0} %); T c/{t} {}, {k} {}, asm/{t} {a}; bytes c/{t} {}, {k} {}",
            share(alg),
            share(comp),
            orig.t,
            tw.t,
            orig.bytes,
            tw.bytes
        ));
    }
    out
}

/// What switching off each optimisation costs over the suite.
fn ablate(now: &BTreeMap<String, Row>) {
    println!("\nablation (each optimisation off; geometric mean slow-down, total T-states):");
    for name in zxc::Opt::names() {
        let o = Options { opt: zxc::Opt::all().without(name), ..opts() };
        let (rows, errors) = measure_suite(&o);
        assert!(errors.is_empty(), "with {name} off:\n{}", errors.join("\n"));
        let ratios: Vec<f64> = rows.iter().filter_map(|(k, r)| now.get(k).map(|n| r.t as f64 / n.t as f64)).collect();
        let worst = rows
            .iter()
            .filter_map(|(k, r)| now.get(k).map(|n| (r.t as f64 / n.t as f64, k)))
            .fold((1.0, String::new()), |a, (x, k)| if x > a.0 { (x, k.clone()) } else { a });
        let total: u64 = rows.values().map(|r| r.t).sum();
        let bytes: i64 = rows.values().map(|r| r.bytes as i64).sum::<i64>() - now.values().map(|r| r.bytes as i64).sum::<i64>();
        println!(
            "  -fno-{name:<12} {:>6.3}x  total {total:>10} T  code {bytes:+} bytes  worst {} {:.2}x",
            geomean(&ratios),
            worst.1,
            worst.0
        );
    }
}

// ------------------------------------------------------------ profiler

/// The exact profile of the timed part (T-states per instruction, as
/// Ferrite's profiler counts them): `ZXC_PROF=c/sieve,asm/sieve cargo
/// test -p zxc --release --test bench -- --ignored profile --nocapture`
/// prints the time per function and the hottest lines of the generated
/// assembler (`ZXC_PROF_LINES=n`, default 40). `ZXC_OFF` applies.
#[test]
#[ignore = "a tool: ZXC_PROF=c/sieve,..."]
fn profile() {
    let want = std::env::var("ZXC_PROF").unwrap_or_default();
    let top: usize = std::env::var("ZXC_PROF_LINES").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
    let all = suite().into_iter().chain(programs("asm", Lang::Asm));
    for p in all.filter(|p| p.pending.is_none() && want.split(',').any(|w| w == p.name)) {
        let b = build(&p, &opts()).unwrap_or_else(|e| panic!("{}: {}", p.name, e.join("\n")));
        let entry = if p.lang == Lang::Asm { b.symbol("start") } else { None };
        let mut s = Session::new(&b, entry, false);
        s.machine.poke(MARK, 0);
        let mut t_at = vec![0u64; 65536];
        let mut n_at = vec![0u64; 65536];
        let mut on = false;
        let mut total = 0u64;
        while !s.done() && s.tstates < MAX_T {
            let pc = s.pc() as usize;
            let t0 = s.tstates;
            s.step();
            if on {
                t_at[pc] += s.tstates - t0;
                n_at[pc] += 1;
                total += s.tstates - t0;
            }
            match s.machine.peek(MARK) {
                1 => on = true,
                2 => on = false,
                _ => {}
            }
        }
        println!("== {}: {total} T-states", p.name);
        // By function (the debug info's ranges).
        let mut by_fn: Vec<(u64, String)> = b
            .debug
            .functions
            .iter()
            .map(|f| {
                let t: u64 = f.ranges.iter().map(|&(a, n)| (0..n as usize).map(|k| t_at[(a.addr as usize + k) & 0xFFFF]).sum::<u64>()).sum();
                (t, f.name.clone())
            })
            .filter(|x| x.0 > 0)
            .collect();
        by_fn.sort_by_key(|x| std::cmp::Reverse(x.0));
        for (t, n) in &by_fn {
            println!("  {:>10} T {:>5.1}%  {n}", t, *t as f64 * 100.0 / total.max(1) as f64);
        }
        // The hottest lines, in address order.
        let mut lines: Vec<(u64, u64, u16, String)> = b
            .assembly
            .listing
            .iter()
            .filter(|l| !l.bytes.is_empty())
            .map(|l| (t_at[l.address as usize], n_at[l.address as usize], l.address, l.source.trim_end().to_string()))
            .filter(|x| x.0 > 0)
            .collect();
        let mut by_t: Vec<u64> = lines.iter().map(|x| x.0).collect();
        by_t.sort_unstable_by(|a, b| b.cmp(a));
        let cut = by_t.get(top.saturating_sub(1)).copied().unwrap_or(0);
        lines.retain(|x| x.0 >= cut.max(1));
        lines.sort_by_key(|x| x.2);
        for (t, n, a, src) in lines {
            println!("  {a:04X} {t:>9} {n:>7}  {src}");
        }
    }
}

// ------------------------------------------------------------ scoreboard

/// Sinclair BASIC text to a tokenised program: the shared tokeniser
/// (every keyword; numbers get their hidden five-byte form).
fn tokenise(listing: &str) -> Vec<u8> {
    common::rom::tokenise(listing)
}

fn wpoke(m: &mut zx::Machine, a: u16, v: u16) {
    m.poke(a, v as u8);
    m.poke(a + 1, (v >> 8) as u8);
}

fn wpeek(m: &zx::Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a + 1) as u16) << 8
}

/// A Sinclair BASIC program run by the 48K ROM (typed `RUN`): T-states
/// between the markers (interrupts on, or off from the first marker on),
/// and the screen afterwards.
fn rom_run(listing: &str, interrupts: bool) -> Result<(u64, String), String> {
    let prog = tokenise(listing);
    let mut m = zxc::run::booted();
    // As LOAD leaves it: the program at PROG, no variables, an empty
    // edit line.
    let p = wpeek(&m, 23635);
    for (i, x) in prog.iter().enumerate() {
        m.poke(p + i as u16, *x);
    }
    let vars = p + prog.len() as u16;
    wpoke(&mut m, 23627, vars);
    m.poke(vars, 0x80);
    let e = vars + 1;
    wpoke(&mut m, 23641, e);
    m.poke(e, 0x0D);
    m.poke(e + 1, 0x80);
    wpoke(&mut m, 23643, e); // K_CUR
    for sv in [23649, 23651, 23653] {
        wpoke(&mut m, sv, e + 2); // WORKSP, STKBOT, STKEND
    }
    m.poke(MARK, 0);
    // K mode: R is RUN, then ENTER.
    for (key, frames) in [(zx::Key::R, 4), (zx::Key::Enter, 0)] {
        m.key(key, true);
        for _ in 0..frames {
            m.run_frame();
        }
        if frames > 0 {
            m.key(key, false);
            for _ in 0..4 {
                m.run_frame();
            }
        }
    }
    let frame = m.model().frame_tstates() as u64;
    let mut t = 0u64;
    let (mut t0, mut t1) = (None, None);
    let mut released = false;
    while t < MAX_T {
        let (f0, ft0) = (m.frame_count(), m.frame_tstate());
        m.step_instruction();
        t += ((m.frame_count() - f0) as i64 * frame as i64 + m.frame_tstate() as i64 - ft0 as i64).max(0) as u64;
        if !released && t > 3 * frame {
            m.key(zx::Key::Enter, false);
            released = true;
        }
        let k = m.peek(MARK);
        if t0.is_none() && k == 1 {
            t0 = Some(t);
            if !interrupts {
                let c = m.cpu_mut();
                c.iff1 = false;
                c.iff2 = false;
            }
        } else if t0.is_some() && k == 2 {
            t1 = Some(t);
            if !interrupts {
                let c = m.cpu_mut();
                c.iff1 = true;
                c.iff2 = true;
            }
            break;
        }
    }
    let (Some(a), Some(b)) = (t0, t1) else { return Err("the ROM run did not reach both markers".into()) };
    for _ in 0..25 {
        m.run_frame();
    }
    Ok((b - a, zxc::run::screen_text(&m)))
}

/// A zxbc build of a BASIC program, timed (`ints`: with the ROM's
/// interrupt running).
fn zxbc_run(zxbc: &Path, p: &Prog, level: u8, ints: bool) -> Result<Timed, String> {
    let file = format!("{}.bas", p.name.rsplit('/').next().unwrap());
    let out = zxc::zxbc::compile(zxbc, &[(file, p.text.clone())], &zxc::zxbc::ZxbcOptions { opt: Some(level), ..Default::default() })?;
    let r = time_session(Session::from_image(&out.image(), out.org, ints), false)?;
    check(p, &r)?;
    Ok(r)
}

/// Seconds at 3.5 MHz.
fn secs(t: u64) -> f64 {
    t as f64 / 3_500_000.0
}

#[test]
#[ignore = "needs zxbc (tools/zxbc-oracle.sh); about a minute"]
fn scoreboard() {
    let Some(zxbc) = zxc::zxbc::find() else {
        println!("no zxbc: run tools/zxbc-oracle.sh");
        return;
    };
    let version = zxc::zxbc::version(&zxbc).unwrap_or_default();
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    let mut secs_rows: Vec<String> = Vec::new();
    for p in programs("bas", Lang::Basic) {
        let short = p.name.trim_start_matches("bas/").to_string();
        for level in [2u8, 3] {
            match zxbc_run(&zxbc, &p, level, false) {
                Ok(r) => {
                    rows.insert(format!("zxbc{level}/{short}"), Row { t: r.t, bytes: 0 });
                }
                Err(e) => panic!("{} with zxbc -O{level}: {e}", p.name),
            }
        }
    }
    let mut rom = BTreeMap::new();
    for p in programs("sinclair", Lang::Sinclair) {
        let short = p.name.trim_start_matches("sinclair/").to_string();
        let (t, screen) = rom_run(&p.text, false).unwrap_or_else(|e| panic!("{}: {e}", p.name));
        let want = header(&p.text, "expect:");
        assert!(want.is_none_or(|w| screen.lines().any(|l| l.starts_with(&w))), "{}: {screen}", p.name);
        rows.insert(format!("rom/{short}"), Row { t, bytes: 0 });
        let (ti, _) = rom_run(&p.text, true).unwrap();
        rom.insert(short, ti);
    }
    // The published-style figure: seconds with the ROM's interrupt on.
    // BM1-BM8 and the graphics benchmarks (gplot, gline, garc, gcircle).
    for p in programs("bas", Lang::Basic).iter().filter(|p| p.name.starts_with("bas/bm") || p.name.starts_with("bas/g")) {
        let short = p.name.trim_start_matches("bas/");
        let z2 = zxbc_run(&zxbc, p, 2, true).map(|r| secs(r.t)).unwrap_or(f64::NAN);
        let z3 = zxbc_run(&zxbc, p, 3, true).map(|r| secs(r.t)).unwrap_or(f64::NAN);
        let zx = if p.pending.is_some() {
            f64::NAN
        } else {
            let b = build(p, &opts()).unwrap();
            time_session(Session::new(&b, None, true), false).map(|r| secs(r.t)).unwrap_or(f64::NAN)
        };
        let r = rom.get(short).map_or(f64::NAN, |t| secs(*t));
        secs_rows.push(format!("# seconds {short:<5} rom {r:>8.3}  zxbc-O2 {z2:>7.4}  zxbc-O3 {z3:>7.4}  zxc {zx:>7.4}"));
    }
    let mut text = format(&rows, &format!("Scoreboard references: zxbc {version} at -O2 / -O3 (zxbc2/, zxbc3/), the 48K ROM's BASIC (rom/)"));
    text += "# Published-style figures: seconds at 3.5 MHz between the markers with the\n# ROM's IM 1 interrupt running (T-states / 3 500 000).\n";
    for l in &secs_rows {
        text += l;
        text.push('\n');
    }
    std::fs::write(bench_dir().join("scoreboard.txt"), &text).unwrap();
    println!("{text}");
}

// ------------------------------------------------------------ debug quality

/// The share of source statements with a breakpoint address and of
/// (variable, statement) pairs whose location is known, over the
/// suite's release builds.
#[test]
fn debug_quality() {
    let (mut stmts, mut with_bp, mut pairs, mut known) = (0u64, 0u64, 0u64, 0u64);
    for p in suite().iter().filter(|p| p.pending.is_none()) {
        let dbg = build(p, &Options { profile: Profile::Debug, ..Default::default() }).unwrap();
        let rel = build(p, &opts()).unwrap();
        let file = p.name.rsplit('/').next().unwrap();
        let file = format!("{file}.{}", if p.lang == Lang::C { "c" } else { "bas" });
        let lines: std::collections::BTreeSet<u32> = dbg
            .debug
            .lines
            .iter()
            .filter(|r| r.is_stmt() && dbg.debug.files[r.file as usize].path == file)
            .map(|r| r.line)
            .collect();
        for l in &lines {
            stmts += 1;
            let bps = rel.debug.breakpoints(&file, *l);
            if bps.is_empty() {
                continue;
            }
            with_bp += 1;
            for a in bps {
                for (_, loc) in rel.debug.visible_variables(a) {
                    pairs += 1;
                    if loc != zxc_debug::Location::OptimisedOut {
                        known += 1;
                    }
                }
            }
        }
    }
    let pct = |a: u64, b: u64| if b == 0 { 100.0 } else { a as f64 * 100.0 / b as f64 };
    println!(
        "debug quality (release): {:.1}% of {stmts} statements have a breakpoint, {:.1}% of {pairs} (variable, statement) locations known",
        pct(with_bp, stmts),
        pct(known, pairs)
    );
}
