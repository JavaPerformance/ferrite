//! `zxc` compiles C, Ferrite BASIC and hand-written assembler for the ZX Spectrum.
//!
//! ```text
//! zxc [compile] FILE... [OPTIONS]
//! zxc run FILE... [OPTIONS]
//! zxc build DIR
//! ```
//!
//! `zxc --help` lists the options (also in the crate README).
//!
//! FILEs are `.bas` (Ferrite BASIC), `.c` (translation units), `.asm`/`.s`/`.z80` (assembler) or
//! `.ir` (zxc IR text). KIND is `tap` and `fdbg` (the default), `asm`,
//! `ir`, `bin` or `lst`; `-o -` writes a single kind to standard output.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use zxc::{Options, Profile, SourceFile};

const USAGE: &str = "\
usage: zxc [compile] FILE... [OPTIONS]
       zxc run FILE... [OPTIONS]
       zxc build DIR
       zxc check --compat FILE.bas...
       zxc differ [--release] FILE.bas... | zxc differ [--release] --fuzz[-float|-demote] FIRST COUNT [DIR]
       zxc oracle FILE.bas [VARIABLE...]";

const HELP: &str = "\
Compile C or BASIC (with hand-written assembler) for the ZX Spectrum.

Ferrite BASIC independently implements the Boriel ZX BASIC dialect created by
José Manuel Rodríguez de la Rosa (Boriel). See licenses/boriel/README.md
in the desktop package for upstream credits and licences.

Inputs are .c translation units, .bas BASIC (the first is the main program),
assembler (.asm, .s, .z80) or one .ir file (zxc IR text).
`zxc run` builds the program, runs main on a headless 48K and prints its
result and T-states. `zxc build DIR` builds the game project in DIR (the
folder with ferrite-game.toml, as the studio does) and writes its tapes,
debug info and generated bindings (build/include/kit.h, kit.bas, asm.h,
asm.bas) into DIR/build. `zxc check --compat` lists every BASIC feature of a
later milestone the program uses (all of them, not just the first), and
every zxc extension zxbc does not build (TYPE, PTR, EXTERN, CONTRACT, a
String passed for a text parameter).

With zxbc installed (tools/zxbc-oracle.sh puts it in target/zxbc-venv; or
ZXBC=path): `zxc differ` builds BASIC programs with zxc and with zxbc, runs
both and compares the screen, border and variables (`--fuzz`: generated
programs, seeds FIRST.., differing ones written to DIR; `--fuzz-float`:
generated Float and Fixed programs; `--fuzz-demote`: FOR loops over Float
counters); `zxc oracle`
shows what zxbc's build of a program prints and the named variables.

Options:
  -o NAME             output name without extension (default: the first FILE's);
                      -o - writes a single --emit kind to standard output
  --emit KIND         what to write; repeatable. tap (a tape with a BASIC loader)
                      and fdbg (debug info) by default; also asm, ir, bin, lst
  --release           optimised build (debug info may say \"optimised out\")
  -Os, --size         optimised for size: release optimisations that do not
                      grow the code (no loop unrolling, inlining only where it
                      shrinks the program); [compile] opt = \"size\" in a project
  --debug             debug build: every variable in memory at every statement
                      (the default)
  --org ADDR          address of the compiled code (default 32768 with a C main;
                      after the assembler with an asm main). 0x8000 and $8000 work
  -D NAME[=VALUE]     define a preprocessor macro (VALUE defaults to 1)
  -I DIR              search DIR for #include <...>
  --signed-char       plain char is signed (default unsigned)
  --sinclair          BASIC: zxbc's --sinclair (array and string base 1,
                      case-insensitive, POINT/ATTR/SCREEN$ built in) and
                      the ROM's graphics pixel for pixel (176 lines; the
                      ROM's lines, circles and arcs)
  --no-start          no start-up code: a library called from assembler
  --no-comments       leave the source-line comments out of the generated asm
  --next, --no-next   the newer optimisations (M7.1, M9; release builds; on by
                      default): pointer induction variables, 8-bit multiplies
                      by constants, shifts, byte range compares, field
                      offsets, repeated constant loads, bytes through block
                      parameters and switches, flag-aware peepholes, HL
                      reuse; [compile] next = false in a project, ZXC_NEXT=0
  --fno-NAME          switch optimisation NAME off (release builds): mem2reg,
                      simplify, globals, regalloc and the others `zxc --ablate`
                      lists
  --ablate            with run (implies --release): build and run once per
                      optimisation with only that one off, and print what it
                      costs to lose it (T-states, code bytes)
  --max-tstates N     with run: give up after N T-states (default 210000000,
                      about a minute)
  --profile-out FILE  with run: write where the T-states went (per function
                      and source line) to FILE, for --profile-use
  --profile-use FILE  profile-guided optimisation from FILE (written by
                      --profile-out or the studio's profiler): calls on hot
                      lines are inlined first, code that never ran is not
                      grown; [compile] profile = \"FILE\" in a project
  -h, --help          this help
  -V, --version       the version";

fn usage() -> ExitCode {
    eprintln!("{USAGE}\n(zxc --help lists the options)");
    ExitCode::from(2)
}

fn number(s: &str) -> Option<u64> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix('$')) {
        u64::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

#[cfg(feature = "run")]
fn run(b: &zxc::Build, max_t: u64, profile_out: Option<&str>) -> ExitCode {
    // BASIC programs run as from RANDOMIZE USR (interrupts on) and show
    // their screen.
    let basic = b.module.files.iter().any(|f| f.lang == zxc_debug::Lang::Basic);
    let mut s = zxc::run::Session::new(b, None, basic);
    // `--profile-out FILE`: the T-states at every address, mapped to
    // functions and lines for `--profile-use` (PGO).
    if let Some(path) = profile_out {
        let mut t_at = vec![0u64; 65536];
        while !s.done() && s.tstates < max_t {
            let (pc, t0) = (s.pc() as usize, s.tstates);
            s.step();
            t_at[pc] += s.tstates - t0;
        }
        if let Err(e) = std::fs::write(path, b.debug.compiler_profile(&t_at)) {
            eprintln!("zxc: {path}: {e}");
            return ExitCode::FAILURE;
        }
    }
    let r = s.finish(max_t);
    if basic {
        print!("{}", zxc::run::screen_text(&r.machine));
        println!("border {}", r.machine.border());
    }
    if !r.returned {
        eprintln!("zxc: the program did not return within {max_t} T-states (PC {:04X})", r.machine.cpu().pc);
        return ExitCode::FAILURE;
    }
    println!("result {} ({:#06x}), {} T-states", r.bc, r.bc, r.tstates);
    // Debugging aid: ZXC_DUMP=ADDR:N[,...] shows memory after the run.
    if let Ok(d) = std::env::var("ZXC_DUMP") {
        for part in d.split(',') {
            let (a, n) = part.split_once(':').unwrap_or((part, "16"));
            let (Some(a), Some(n)) = (number(a), number(n)) else { continue };
            let bytes: Vec<String> = (0..n as u16).map(|i| format!("{:02X}", r.machine.peek((a as u16).wrapping_add(i)))).collect();
            println!("{a:04X}: {}", bytes.join(" "));
        }
    }
    ExitCode::SUCCESS
}

/// T-states of a run and bytes of code and data.
#[cfg(feature = "run")]
fn measure(b: &zxc::Build, max_t: u64) -> Option<(u64, usize)> {
    let basic = b.module.files.iter().any(|f| f.lang == zxc_debug::Lang::Basic);
    let r = if basic { zxc::run::Session::new(b, None, true).finish(max_t) } else { zxc::run::run(b, max_t) };
    let bytes = b.image().iter().map(|(_, x)| x.len()).sum();
    r.returned.then_some((r.tstates, bytes))
}

#[cfg(not(feature = "run"))]
fn measure(_: &zxc::Build, _: u64) -> Option<(u64, usize)> {
    None
}

/// `zxc run --ablate`: the cost of switching each optimisation off.
fn ablation(build: &dyn Fn(&Options) -> Result<zxc::Build, Vec<String>>, o: &Options, max_t: u64) -> ExitCode {
    let all = match build(o).map(|b| measure(&b, max_t)) {
        Ok(Some(m)) => m,
        Ok(None) => {
            eprintln!("zxc: the program did not return");
            return ExitCode::FAILURE;
        }
        Err(errs) => {
            for e in errs {
                eprintln!("{e}");
            }
            return ExitCode::FAILURE;
        }
    };
    println!("all optimisations: {} T-states, {} bytes", all.0, all.1);
    for name in zxc::Opt::names() {
        let mut oo = o.clone();
        oo.opt = o.opt.clone().without(name);
        match build(&oo).map(|b| measure(&b, max_t)) {
            Ok(Some((t, n))) => println!(
                "without {name:<10} {t:>10} T-states ({:+.1}%), {n:>6} bytes ({:+})",
                (t as f64 / all.0 as f64 - 1.0) * 100.0,
                n as i64 - all.1 as i64
            ),
            Ok(None) => println!("without {name:<10} did not return"),
            Err(e) => println!("without {name:<10} build failed: {}", e.first().map_or("", |s| s.as_str())),
        }
    }
    ExitCode::SUCCESS
}

#[cfg(not(feature = "run"))]
fn run(_: &zxc::Build, _: u64, _: Option<&str>) -> ExitCode {
    eprintln!("zxc: built without the `run` feature");
    ExitCode::FAILURE
}

/// `zxc oracle FILE.bas [VAR...]`: build with the development zxbc, run
/// it (interrupts on, as RANDOMIZE USR) and print the screen as text, the
/// border and the named variables (bytes from their map addresses).
#[cfg(feature = "run")]
fn oracle(args: &[String]) -> ExitCode {
    let Some(file) = args.first() else { return usage() };
    let Some(zxbc) = zxc::zxbc::find() else {
        eprintln!("zxc: no zxbc (run tools/zxbc-oracle.sh or set ZXBC)");
        return ExitCode::FAILURE;
    };
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("zxc: {file}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let name = Path::new(file).file_name().unwrap().to_string_lossy().into_owned();
    let out = match zxc::zxbc::compile(&zxbc, &[(name, text)], &zxc::zxbc::ZxbcOptions::default()) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    for m in &out.messages {
        eprintln!("{m}");
    }
    let r = zxc::run::Session::from_image(&out.image(), out.org, true).finish(3_500_000 * 20);
    print!("{}", zxc::run::screen_text(&r.machine));
    println!("border {} returned {} bc {} ({} T)", r.machine.border(), r.returned, r.bc, r.tstates);
    if std::env::var("ZXC_ATTRS").is_ok() {
        for row in 0..24u16 {
            let line: Vec<String> = (0..32u16).map(|c| format!("{:02X}", r.machine.peek(0x5800 + row * 32 + c))).collect();
            println!("{row:2}: {}", line.join(""));
        }
    }
    if let Ok(d) = std::env::var("ZXC_DUMP") {
        for part in d.split(',') {
            let (a, n) = part.split_once(':').unwrap_or((part, "16"));
            let (Some(a), Some(n)) = (number(a), number(n)) else { continue };
            let bytes: Vec<String> = (0..n as u16).map(|i| format!("{:02X}", r.machine.peek(a as u16 + i))).collect();
            println!("{a:04X}: {}", bytes.join(" "));
        }
    }
    for v in &args[1..] {
        let (n, w) = v.split_once(':').unwrap_or((v, "2"));
        let w: u16 = w.parse().unwrap_or(2);
        match out.symbol(&format!("_{n}")) {
            Some(a) => {
                let bytes: Vec<String> = (0..w).map(|i| format!("{:02X}", r.machine.peek(a + i))).collect();
                let val = (0..w.min(4)).rev().fold(0u32, |v, i| v << 8 | r.machine.peek(a + i) as u32);
                println!("{n} @{a:04X} = {} ({val})", bytes.join(" "));
            }
            None => println!("{n}: not in the map"),
        }
    }
    ExitCode::SUCCESS
}

/// `zxc differ FILE.bas...`: zxc against the development zxbc (screen,
/// border, variables). `zxc differ --fuzz FIRST COUNT [DIR]`: generated
/// programs (seeds FIRST..FIRST+COUNT); differing ones are written to DIR.
/// `--fuzz-float`: the same with Float and Fixed programs;
/// `--fuzz-demote`: with FOR loops over Float counters (Float demotion).
/// `--release` builds zxc's side optimised (default: debug).
#[cfg(feature = "run")]
fn differ(files: &[String]) -> ExitCode {
    let release = files.iter().any(|a| a == "--release");
    let files: Vec<String> = files.iter().filter(|a| *a != "--release").cloned().collect();
    let opts = Options { profile: if release { Profile::Release } else { Profile::Debug }, ..Options::default() };
    let mut bad = 0;
    if files.first().is_some_and(|a| a == "--fuzz" || a == "--fuzz-float" || a == "--fuzz-demote") {
        let generate: fn(u64) -> String = match files[0].as_str() {
            "--fuzz-float" => zxc_basic::fuzz::program_float,
            "--fuzz-demote" => zxc_basic::fuzz::program_demote,
            _ => zxc_basic::fuzz::program,
        };
        let first: u64 = files.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let count: u64 = files.get(2).and_then(|s| s.parse().ok()).unwrap_or(100);
        let dir = files.get(3);
        let (mut ok, mut oracle_failed) = (0, 0);
        for seed in first..first + count {
            let p = generate(seed);
            match zxc::differ::compare(&p, &opts) {
                Ok(zxc::differ::Verdict::Same(_)) => ok += 1,
                Ok(zxc::differ::Verdict::OracleFailed(_)) => oracle_failed += 1,
                Ok(zxc::differ::Verdict::NoOracle) => {
                    eprintln!("zxc: no zxbc");
                    return ExitCode::FAILURE;
                }
                Err(e) => {
                    bad += 1;
                    println!("seed {seed}: DIFFERENT\n{e}");
                    if let Some(d) = dir {
                        let _ = std::fs::write(format!("{d}/fuzz{seed}.bas"), &p);
                    }
                }
            }
        }
        println!("{ok} of {count} identical, {bad} different, {oracle_failed} not compiled by zxbc (its internal errors)");
        return if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap_or_default();
        match zxc::differ::compare(&text, &opts) {
            Ok(zxc::differ::Verdict::Same(r)) => println!("{f}: ok: {r}"),
            Ok(zxc::differ::Verdict::NoOracle) => println!("{f}: no zxbc"),
            Ok(zxc::differ::Verdict::OracleFailed(e)) => println!("{f}: zxbc failed: {e}"),
            Err(e) => {
                bad += 1;
                println!("{f}: DIFFERENT\n{e}");
            }
        }
    }
    if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(not(feature = "run"))]
fn differ(_: &[String]) -> ExitCode {
    eprintln!("zxc: built without the `run` feature");
    ExitCode::FAILURE
}

#[cfg(not(feature = "run"))]
fn oracle(_: &[String]) -> ExitCode {
    eprintln!("zxc: built without the `run` feature");
    ExitCode::FAILURE
}

/// `zxc build DIR`: the project build (`zxc::project`), files written
/// as the studio writes them.
fn build_dir(args: &[String]) -> ExitCode {
    let [dir] = args else {
        eprintln!("usage: zxc build DIR (the folder with ferrite-game.toml)");
        return ExitCode::from(2);
    };
    let dir = Path::new(dir);
    let read = |p: &str| std::fs::read(dir.join(p));
    let built = zx_pack::include::read_manifest(&read)
        .and_then(|m| zxc::project::build_project_with(&m, &read, &zxc::project::lister(dir)).map(|b| (m, b)));
    let (m, b) = match built {
        Ok(x) => x,
        Err(e) => {
            for x in &e.errors {
                eprintln!("{}:{}:{}: error: {}", x.file, x.line, x.column, x.message);
            }
            eprintln!("zxc: {}", e.message);
            return ExitCode::FAILURE;
        }
    };
    for w in &b.build.warnings {
        eprintln!("{w}");
    }
    // 128K banking (M8): what is in each bank, what is free (on stderr
    // with the warnings: stdout lists the files written).
    if let Some(map) = &b.build.bank_map {
        eprint!("{map}");
    }
    let fdbg = (format!("{}.fdbg", m.output_name()), b.fdbg().into_bytes());
    let mut written = Vec::new();
    let files = b.output.files.iter().map(|f| (format!("build/{}", f.name), &f.data[..]));
    let generated = b.generated.iter().map(|(p, t)| (p.clone(), t.as_bytes()));
    for (path, data) in files.chain([(format!("build/{}", fdbg.0), &fdbg.1[..])]).chain(generated) {
        let p = dir.join(&path);
        if let Err(e) = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&p, data)) {
            eprintln!("zxc: {}: {e}", p.display());
            return ExitCode::FAILURE;
        }
        written.push(path);
    }
    println!("{}", written.join("\n"));
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "build") {
        return build_dir(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "oracle") {
        return oracle(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "differ") {
        return differ(&args[1..]);
    }
    let mut cmd = "compile";
    if let Some(first) = args.first()
        && (first == "compile" || first == "run" || first == "check")
    {
        cmd = match first.as_str() {
            "run" => "run",
            "check" => "check",
            _ => "compile",
        };
        args.remove(0);
        // `zxc check --compat FILE...`
        if cmd == "check" {
            args.retain(|a| a != "--compat");
        }
    }
    let mut o = Options::default();
    let mut files = Vec::new();
    let mut out: Option<String> = None;
    let mut emit: Vec<String> = Vec::new();
    let mut incdirs: Vec<PathBuf> = Vec::new();
    let mut max_t: u64 = 3_500_000 * 60;
    let mut ablate = false;
    let mut profile_out: Option<String> = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}\n\n{HELP}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("zxc {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "-o" => out = it.next(),
            "--emit" => match it.next() {
                Some(k) => emit.push(k),
                None => return usage(),
            },
            "--release" => o.profile = Profile::Release,
            "-Os" | "--size" => {
                o.profile = Profile::Release;
                o.size = true;
            }
            "--debug" => o.profile = Profile::Debug,
            "--next" => o.next = true,
            "--no-next" => o.next = false,
            "--signed-char" => o.signed_char = true,
            "--sinclair" => o.basic.sinclair = true,
            "--no-start" => o.start = false,
            "--no-comments" => o.comments = false,
            "--ablate" => ablate = true,
            "--profile-out" => match it.next() {
                Some(p) => profile_out = Some(p),
                None => return usage(),
            },
            "--profile-use" => {
                let Some(p) = it.next() else { return usage() };
                match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| zxc_ir::passes::pgo::Profile::parse(&t)) {
                    Ok(prof) => o.pgo = Some(std::sync::Arc::new(prof)),
                    Err(e) => {
                        eprintln!("zxc: {p}: {e}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            s if s.starts_with("--fno-") => {
                let name = &s[6..];
                if !zxc::Opt::names().contains(&name) {
                    eprintln!("zxc: unknown optimisation {name} (known: {})", zxc::Opt::names().join(", "));
                    return usage();
                }
                o.opt = o.opt.clone().without(name);
            }
            "--org" => match it.next().as_deref().and_then(number) {
                Some(n) if n <= 0xFFFF => o.org = Some(n as u16),
                _ => return usage(),
            },
            "--max-tstates" => match it.next().as_deref().and_then(number) {
                Some(n) => max_t = n,
                None => return usage(),
            },
            "-I" => match it.next() {
                Some(d) => incdirs.push(d.into()),
                None => return usage(),
            },
            "-D" => match it.next() {
                Some(d) => {
                    let (n, v) = d.split_once('=').unwrap_or((&d, "1"));
                    o.defines.push((n.into(), v.into()));
                }
                None => return usage(),
            },
            s if s.starts_with("-D") => {
                let d = &s[2..];
                let (n, v) = d.split_once('=').unwrap_or((d, "1"));
                o.defines.push((n.into(), v.into()));
            }
            s if s.starts_with("-I") => incdirs.push(s[2..].into()),
            s if s.starts_with('-') && s != "-" => {
                eprintln!("zxc: unknown option {s}");
                return usage();
            }
            _ => files.push(a),
        }
    }
    if files.is_empty() {
        return usage();
    }
    let (mut c, mut asm, mut ir, mut bas) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for f in &files {
        let text = match std::fs::read_to_string(f) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("zxc: {f}: {e}");
                return ExitCode::FAILURE;
            }
        };
        let s = SourceFile::new(f, &text);
        match Path::new(f).extension().and_then(|e| e.to_str()).unwrap_or("") {
            "c" | "h" => c.push(s),
            "ir" => ir.push(s),
            "bas" | "bi" => bas.push(s),
            _ => asm.push(s),
        }
    }
    let include = |name: &str, system: bool| -> Option<String> {
        if !system {
            return std::fs::read_to_string(name).ok();
        }
        incdirs.iter().find_map(|d| std::fs::read_to_string(d.join(name)).ok())
    };
    if cmd == "check" {
        let ds = zxc::check_basic(&bas, &include, &o);
        let n = ds.iter().filter(|d| d.is_unsupported()).count();
        for d in &ds {
            eprintln!("{d}");
        }
        if ds.iter().any(|d| d.is_error()) {
            let e = ds.iter().filter(|d| d.is_error()).count();
            eprintln!("zxc: {n} unsupported feature{} ({e} error{} in all)", if n == 1 { "" } else { "s" }, if e == 1 { "" } else { "s" });
            return ExitCode::FAILURE;
        }
        let x = ds.iter().filter(|d| d.is_extension()).count();
        if x > 0 {
            eprintln!("zxc: no unsupported features; {x} zxc extension{} (zxbc does not build this program)", if x == 1 { "" } else { "s" });
        } else {
            eprintln!("zxc: no unsupported features");
        }
        return ExitCode::SUCCESS;
    }
    let build = |o: &Options| {
        if !bas.is_empty() {
            zxc::build_basic(&bas, &asm, &include, o)
        } else if let Some(i) = ir.first() {
            zxc::build_ir(&i.text, &asm, o)
        } else if c.is_empty() {
            zxc::build_asm(&asm, o)
        } else {
            zxc::build_c(&c, &asm, &include, o)
        }
    };
    if ablate {
        if cmd != "run" {
            eprintln!("zxc: --ablate goes with run");
            return usage();
        }
        o.profile = Profile::Release;
        return ablation(&build, &o, max_t);
    }
    let built = if !bas.is_empty() {
        if !c.is_empty() || !ir.is_empty() {
            eprintln!("zxc: BASIC is compiled with assembler files (C goes through a project)");
            return ExitCode::FAILURE;
        }
        zxc::build_basic(&bas, &asm, &include, &o)
    } else if let Some(i) = ir.first() {
        if !c.is_empty() || ir.len() > 1 {
            eprintln!("zxc: an .ir file is compiled on its own (with assembler files)");
            return ExitCode::FAILURE;
        }
        zxc::build_ir(&i.text, &asm, &o)
    } else if c.is_empty() {
        zxc::build_asm(&asm, &o)
    } else {
        zxc::build_c(&c, &asm, &include, &o)
    };
    let b = match built {
        Ok(b) => b,
        Err(errs) => {
            for e in errs {
                eprintln!("{e}");
            }
            return ExitCode::FAILURE;
        }
    };
    for w in &b.warnings {
        eprintln!("{w}");
    }
    // 128K banking (M8): banked code is loaded by a project's tape (the
    // 128K bank loader); a single-file tape, `bin` and `zxc run` hold
    // main memory only.
    if let Some(map) = &b.bank_map {
        eprint!("{map}");
        if cmd == "run" || emit.iter().any(|k| k == "tap" || k == "bin") || emit.is_empty() {
            eprintln!(
                "zxc: this program has code or data in 128K banks (__bank, #pragma zxc_bank): build it as a project \
                 with model = \"128k\" (zxc build DIR), whose tape loads the banks; `zxc run` and a single-file \
                 tape hold main memory only (--emit asm, fdbg and ir still work)"
            );
            return ExitCode::FAILURE;
        }
    }

    if cmd == "run" {
        return run(&b, max_t, profile_out.as_deref());
    }

    if emit.is_empty() {
        emit = vec!["tap".into(), "fdbg".into()];
    }
    let stem = out.clone().unwrap_or_else(|| {
        let f = &files[0];
        Path::new(f).with_extension("").to_string_lossy().into_owned()
    });
    let name = Path::new(&stem).file_name().map_or("zxc".into(), |n| n.to_string_lossy().into_owned());
    for k in &emit {
        let data: Vec<u8> = match k.as_str() {
            "tap" => b.tap(&name.chars().take(10).collect::<String>()),
            "fdbg" => b.fdbg().into_bytes(),
            "asm" => b.asm.clone().into_bytes(),
            "ir" => b.ir().into_bytes(),
            "bin" => {
                let img = b.image();
                let Some(lo) = img.iter().map(|c| c.0).min() else { continue };
                let hi = img.iter().map(|c| c.0 as usize + c.1.len()).max().unwrap();
                let mut v = vec![0u8; hi - lo as usize];
                for (a, bytes) in &img {
                    v[*a as usize - lo as usize..*a as usize - lo as usize + bytes.len()].copy_from_slice(bytes);
                }
                v
            }
            "lst" => {
                let mut s = String::new();
                for l in &b.assembly.listing {
                    let hex: String = l.bytes.iter().take(4).map(|x| format!("{x:02X}")).collect();
                    s += &format!("{:04X} {hex:<8} {}\n", l.address, l.source);
                }
                s.into_bytes()
            }
            other => {
                eprintln!("zxc: unknown --emit kind {other}");
                return usage();
            }
        };
        if out.as_deref() == Some("-") {
            use std::io::Write;
            let _ = std::io::stdout().write_all(&data);
            continue;
        }
        let path = format!("{stem}.{k}");
        if let Err(e) = std::fs::write(&path, &data) {
            eprintln!("zxc: {path}: {e}");
            return ExitCode::FAILURE;
        }
        eprintln!("zxc: wrote {path}");
    }
    ExitCode::SUCCESS
}
