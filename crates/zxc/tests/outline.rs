//! M11 compact code (`[compile] compact`, `ZXC_NEXT_EXTRA=outline`;
//! zxc_z80::outline, zxc/src/compact.rs): repeated instruction sequences
//! as shared stubs. Generated programs built with it on (every function)
//! and run on the machine against the debug build in the IR interpreter;
//! the C attribute and the BASIC pragma; the debug info of the stubs; the
//! default output untouched.

mod common;
use common::*;
use zxc::compact::Compact;
use zxc::{Options, Profile, SourceFile};

fn build_compact(name: &str, src: &str, c: Compact) -> Result<zxc::Build, Vec<String>> {
    zxc::build_c(&[SourceFile::new(name, src)], &[], &|_, _| None, &Options { profile: Profile::Release, compact: c, ..Default::default() })
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// A program whose functions repeat statements (the same global and
/// field updates, table lookups and 16-bit arithmetic in several
/// functions and branches), with a recursive function (IX frame), early
/// returns and a loop.
fn program(r: &mut Rng) -> String {
    let mut s = String::from("typedef unsigned char u8; typedef unsigned int u16; typedef int i16;\n");
    s += "struct e { u8 x, y, t; u16 v; i16 dx; };\nstruct e ents[5];\nu8 g0, g1, g2;\nu16 w0, w1;\nconst u8 tab[8] = {3, 1, 4, 1, 5, 9, 2, 6};\nconst u16 wtab[4] = {1000, 2000, 3000, 4000};\n";
    let stmts: Vec<String> = (0..10)
        .map(|_| match r.below(10) {
            0 => format!("g{} = (u8)(g{} + {});", r.below(3), r.below(3), r.below(9)),
            1 => format!("w{} += (u16)g{} * {};", r.below(2), r.below(3), 2 + r.below(6)),
            2 => format!("p->x = (u8)(p->y + tab[g{} & 7]);", r.below(3)),
            3 => format!("p->v = wtab[p->t & 3] + w{};", r.below(2)),
            4 => format!("if (p->dx < 0) p->dx = -p->dx; else p->dx -= {};", r.below(5)),
            5 => format!("w{} = (w{} >> {}) ^ p->v;", r.below(2), r.below(2), 1 + r.below(4)),
            6 => format!("p->t = (u8)((p->t + {}) & 7);", 1 + r.below(3)),
            7 => format!("g{} = tab[(p->x >> 3) & 7];", r.below(3)),
            8 => "w0 = w0 * 3 + w1;".to_string(),
            _ => format!("p->dx += (i16)tab[{}] - 4;", r.below(8)),
        })
        .collect();
    let pick = |r: &mut Rng, n: usize| -> String { (0..n).map(|_| format!("    {}\n", stmts[r.below(stmts.len() as u64) as usize])).collect() };
    let nf = 3 + r.below(3) as usize;
    for f in 0..nf {
        s += &format!("static u16 f{f}(struct e *p, u8 k) {{\n");
        s += &{ let n = 3 + r.below(4) as usize; pick(r, n) };
        s += &format!("    if (k > {}) {{\n", r.below(4));
        s += &{ let n = 2 + r.below(3) as usize; pick(r, n) };
        s += "        return w0 + p->x;\n    }\n";
        s += &{ let n = 2 + r.below(3) as usize; pick(r, n) };
        s += "    return w1 ^ p->v;\n}\n";
    }
    s += "static u16 rec(u8 n) {\n    u16 a = (u16)n * 7;\n    if (n == 0) return w0;\n";
    s += &pick(r, 2).replace("p->", "ents[n & 3].");
    s += "    return a + rec(n - 1);\n}\n";
    s += "int main(void) {\n    u16 t = 0;\n    for (u8 i = 0; i < 5; i++) { ents[i].x = i * 9; ents[i].y = i + 3; ents[i].t = i; ents[i].v = i * 100; ents[i].dx = 2 - i; }\n";
    s += "    for (u8 j = 0; j < 4; j++) {\n";
    for f in 0..nf {
        s += &format!("        t += f{f}(&ents[(j + {f}) % 5], j);\n");
    }
    s += "    }\n    t += rec(4);\n    return t + g0 + g1 + g2;\n}\n";
    s
}

#[test]
fn outlined_programs_match_the_interpreter() {
    let seeds: u64 = std::env::var("ZXC_OUTLINE_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(150);
    let mut used = 0;
    for seed in 0..seeds {
        let mut r = Rng(seed * 7919 + 101);
        let src = program(&mut r);
        let name = format!("ol{seed}.c");
        let d = build(&name, &src, Profile::Debug).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
        let want = run_interp(&d).unwrap_or_else(|e| panic!("{name}: {e}\n{src}"));
        let b = build_compact(&name, &src, Compact::All).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
        used += b.asm.contains("call __zxc_ol") as u32;
        let got = run_machine(&b, 50_000_000).unwrap_or_else(|e| panic!("{name}: {e}\n{src}\n{}", b.asm));
        assert_eq!(got, want, "{name}: machine (compact) vs interpreter\n{src}\n{}", b.asm);
    }
    assert!(used as u64 * 2 >= seeds, "outlining happened in only {used} of {seeds} programs");
}

/// The front end's random programs (zxc_c::fuzz) with every function
/// compact: the same result as the release build without it, and as the
/// IR interpreter wherever that build agrees with it (seeds where the
/// default build already disagrees are another component's bug: counted,
/// not M11's).
fn fuzz_seeds(seeds: std::ops::Range<u64>, threads: usize) -> (u32, u32, Vec<String>) {
    let next = std::sync::Mutex::new(seeds.start);
    let res = std::sync::Mutex::new((0u32, 0u32, Vec::new()));
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                let seed = {
                    let mut n = next.lock().unwrap();
                    if *n >= seeds.end {
                        break;
                    }
                    *n += 1;
                    *n - 1
                };
                let src = zxc_c::fuzz::generate(seed);
                let name = format!("olf{seed}.c");
                let off = build_compact(&name, &src, Compact::Off).map_err(|e| e.join("; ")).and_then(|b| run_machine(&b, 100_000_000).map(|m| (m, run_interp(&b))));
                let all = build_compact(&name, &src, Compact::All).map_err(|e| e.join("; ")).and_then(|b| run_machine(&b, 100_000_000).map(|m| (m, b.asm.contains("call __zxc_ol") || b.asm.contains("jp __zxc_ol"))));
                let mut r = res.lock().unwrap();
                match (off, all) {
                    (Ok((m0, i)), Ok((m1, used))) => {
                        r.0 += used as u32;
                        if m0 != m1 {
                            r.2.push(format!("seed {seed}: compact {m1}, default {m0}"));
                        } else if i.as_ref().ok() != Some(&m1) {
                            r.1 += 1; // (the default build disagrees with the interpreter too)
                        }
                    }
                    (Ok(_), Err(e)) => r.2.push(format!("seed {seed}: compact: {e}")),
                    (Err(_), _) => r.1 += 1,
                }
            });
        }
    });
    res.into_inner().unwrap()
}

#[test]
fn outlined_fuzz_programs_match_the_default() {
    let (used, other, fails) = fuzz_seeds(0..150, 4);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
    assert!(used >= 40, "outlining happened in only {used} of 150 programs");
    eprintln!("150 seeds: compact code in {used}, {other} where the default build disagrees with the interpreter");
}

/// The 10,000-seed run (`fuzz_10000`'s seeds) with compact code on:
/// `ZXC_FUZZ_THREADS` (default 8).
#[test]
#[ignore]
fn outlined_fuzz_10000() {
    let t = std::env::var("ZXC_FUZZ_THREADS").ok().and_then(|s| s.parse().ok()).unwrap_or(8).clamp(1, 8);
    let (used, other, fails) = fuzz_seeds(1000..11_000, t);
    println!("10000 seeds: compact code in {used}, {} mismatches, {other} where the default build disagrees with the interpreter", fails.len());
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

const TWO: &str = "typedef unsigned char u8; typedef unsigned int u16;\n\
    u8 a, b, c; u16 w; const u8 tab[8] = {1, 2, 3, 4, 5, 6, 7, 8};\n\
    __cold static __attribute__((noinline)) void setup(u8 k) { a = tab[k & 7] + b; w = (w >> 3) + a; c = tab[(a >> 2) & 7]; if (k) { a = tab[k & 7] + b; w = (w >> 3) + a; c = tab[(a >> 2) & 7]; } }\n\
    static __attribute__((noinline, cold)) void again(u8 k) { a = tab[k & 7] + b; w = (w >> 3) + a; c = tab[(a >> 2) & 7]; }\n\
    static __attribute__((noinline)) void hot(u8 k) { a = tab[k & 7] + b; w = (w >> 3) + a; c = tab[(a >> 2) & 7]; if (k) { a = tab[k & 7] + b; w = (w >> 3) + a; c = tab[(a >> 2) & 7]; } }\n\
    int main(void) { for (u8 i = 0; i < 9; i++) { b = i; setup(i); hot(i); again(i); } return w + a + c; }\n";

/// Code between two labels of the assembler text.
fn body<'a>(asm: &'a str, label: &str) -> &'a str {
    let s = asm.find(&format!("\n{label}:")).unwrap_or_else(|| panic!("no {label}"));
    let rest = &asm[s + 1..];
    let e = rest[1..].find("\n_").map_or(rest.len(), |e| e + 1);
    &rest[..e]
}

#[test]
fn cold_attribute_selects_the_functions() {
    let b = build_compact("two.c", TWO, Compact::Cold).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let f = |n: &str| b.module.functions.iter().find(|f| f.name == n).unwrap().attrs.cold;
    assert!(f("setup") && f("again") && !f("hot") && !f("main"));
    assert!(b.asm.contains("call __zxc_ol"), "{}", b.asm);
    assert!(body(&b.asm, "_setup").contains("__zxc_ol") && body(&b.asm, "_again").contains("__zxc_ol"), "{}", b.asm);
    assert!(!body(&b.asm, "_hot").contains("__zxc_ol"), "{}", b.asm);
    let want = run_interp(&build("two.c", TWO, Profile::Debug).unwrap()).unwrap();
    assert_eq!(run_machine(&b, 10_000_000).unwrap(), want);
    // every function, and the default (off): no stub at all
    let all = build_compact("two.c", TWO, Compact::All).unwrap();
    assert!(body(&all.asm, "_hot").contains("__zxc_ol"));
    assert_eq!(run_machine(&all, 10_000_000).unwrap(), want);
    let off = build_compact("two.c", TWO, Compact::Off).unwrap();
    assert!(!off.asm.contains("__zxc_ol"));
    let default = build("two.c", TWO, Profile::Release).unwrap();
    assert_eq!(default.asm, off.asm);
    assert!(all.assembly.chunks.iter().map(|c| c.1.len()).sum::<usize>() < off.assembly.chunks.iter().map(|c| c.1.len()).sum::<usize>());
    // the debug profile never outlines
    let dbg = zxc::build_c(&[SourceFile::new("two.c", TWO)], &[], &|_, _| None, &Options { profile: Profile::Debug, compact: Compact::All, ..Default::default() }).unwrap();
    assert!(!dbg.asm.contains("__zxc_ol"));
}

/// `all` with a profile: the hot lines (here `hot`'s, line 5) keep their
/// code; the rest is outlined.
#[test]
fn profile_keeps_hot_lines() {
    let mut p = zxc_ir::passes::pgo::Profile { total: 100_000, ..Default::default() };
    p.funcs.insert("hot".into(), 90_000);
    p.lines.insert(("two.c".into(), 5), 90_000);
    let o = Options { profile: Profile::Release, compact: Compact::All, pgo: Some(std::sync::Arc::new(p)), ..Default::default() };
    let b = zxc::build_c(&[SourceFile::new("two.c", TWO)], &[], &|_, _| None, &o).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(!body(&b.asm, "_hot").contains("__zxc_ol"), "{}", b.asm);
    assert!(body(&b.asm, "_setup").contains("__zxc_ol"), "{}", b.asm);
    let want = run_interp(&build("two.c", TWO, Profile::Debug).unwrap()).unwrap();
    assert_eq!(run_machine(&b, 10_000_000).unwrap(), want);
}

#[test]
fn basic_pragma_marks_cold() {
    // (both inlined into the main program: kept by `zxc_used`, M12a)
    let src = "#pragma zxc_cold\n#pragma zxc_used\nSUB setup(k AS UBYTE)\n    PRINT k\nEND SUB\n#pragma zxc_used\nSUB hot(k AS UBYTE)\n    PRINT k\nEND SUB\nsetup(1)\nhot(2)\n";
    let b = zxc::build_basic(&[SourceFile::new("p.bas", src)], &[], &|_, _| None, &Options { profile: Profile::Release, ..Default::default() })
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let cold: Vec<(String, bool)> = b.module.functions.iter().map(|f| (f.name.to_ascii_lowercase(), f.attrs.cold)).collect();
    assert!(cold.iter().any(|(n, c)| n.contains("setup") && *c), "{cold:?}");
    assert!(cold.iter().any(|(n, c)| n.contains("hot") && !*c), "{cold:?}");
    // the IR text keeps it
    let text = zxc_ir::print::module(&b.module);
    let m2 = zxc_ir::parse::module(&text).unwrap();
    assert_eq!(m2.functions.iter().filter(|f| f.attrs.cold).count(), b.module.functions.iter().filter(|f| f.attrs.cold).count());
}

#[test]
fn debug_info_of_compact_code() {
    let b = build_compact("two.c", TWO, Compact::All).unwrap();
    let d = &b.debug;
    let stubs: Vec<&zxc_debug::Function> = d.functions.iter().filter(|f| f.name == "(compact code)").collect();
    assert!(!stubs.is_empty());
    for s in &stubs {
        assert!(s.skip);
        let a = b.symbol(&s.symbol).unwrap();
        assert_eq!(s.entry.addr, a);
        // no compiled function's range covers a stub
        for f in d.functions.iter().filter(|f| f.lang == zxc_debug::Lang::C) {
            for (r, n) in &f.ranges {
                assert!(!(r.addr <= a && a < r.addr.wrapping_add(*n)), "{} covers {}", f.name, s.symbol);
            }
        }
        // its lines are compiler code (line 0)
        for l in d.lines.iter().filter(|l| l.start.addr >= a && l.start.addr < a + s.ranges[0].1) {
            assert_eq!(l.line, 0, "{l:?}");
        }
    }
    // every call site of a stub is on a source line of its function
    let sites: Vec<_> = d.call_sites.iter().filter(|c| c.callee.starts_with("__zxc_ol")).collect();
    assert!(!sites.is_empty());
    for c in sites {
        assert!(c.line > 0, "{c:?}");
        assert!(d.lines.iter().any(|l| l.start.addr == c.addr.addr && l.line == c.line), "{c:?}");
    }
}

/// Development aid: `ZXC_OUTLINE_DUMP=seed` writes that fuzz program, its
/// release build without and with compact code to `ZXC_OUTLINE_OUT`.
#[test]
#[ignore]
fn dump_fuzz_seed() {
    let (Ok(seed), Ok(out)) = (std::env::var("ZXC_OUTLINE_DUMP"), std::env::var("ZXC_OUTLINE_OUT")) else { return };
    let src = zxc_c::fuzz::generate(seed.parse().unwrap());
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("p.c"), &src).unwrap();
    for (n, c) in [("off", Compact::Off), ("all", Compact::All)] {
        let b = build_compact("p.c", &src, c).unwrap();
        std::fs::write(out.join(format!("{n}.asm")), &b.asm).unwrap();
        eprintln!("{n}: {:?}", run_machine(&b, 100_000_000));
    }
}
