//! M6 C features end to end on the emulated Spectrum: bit-fields in the
//! debugger (.fdbg types, display, watches, conditions), <stdio.h>
//! (printf to the screen, sprintf and snprintf against the host C
//! library, vsprintf from a variadic function, only what is used linked).

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use zxc::Profile;
use zxc::run::Session;
use zxc_debug::expr::{self, Scope, Syntax};
use zxc_debug::{Addr, DebugInfo};

const BITS: &str = "struct S { unsigned a:3; unsigned b:5; int c:4; unsigned d:12; _Bool e:1; signed int f:7; long w:20; };
struct S g = { 5, 17, -3, 0xABC, 1, -60, -70000 };

int use(struct S *p) { return p->a + p->c; }

int main(void)
{
    struct S s = g;
    s.c = -4;
    s.d = 0x123;
    return use(&s);
}
";
const BITS_LINE_RET: u32 = 11;

fn run_to_line(b: &zxc::Build, file: &str, line: u32) -> Session {
    let bps: Vec<u16> = b.debug.breakpoints(file, line).iter().map(|a| a.addr).collect();
    assert!(!bps.is_empty(), "no breakpoint at {file}:{line}");
    let mut s = Session::new(b, None, false);
    while !bps.contains(&s.pc()) {
        assert!(!s.done() && s.steps < 5_000_000, "the breakpoint was not reached");
        s.step();
    }
    s
}

#[test]
fn bitfields_in_the_debugger() {
    for p in [Profile::Debug, Profile::Release] {
        let b = build("bits.c", BITS, p).unwrap_or_else(|e| panic!("{e:?}"));
        let d = &b.debug;
        // The .fdbg keeps bit-field types.
        let back = DebugInfo::from_json(&b.fdbg()).unwrap();
        assert_eq!(&back, d);
        assert!(b.fdbg().contains("\"bitfield\""));
        let s = run_to_line(&b, "bits.c", BITS_LINE_RET);
        let regs = s.regs();
        let m = |a: u16| s.machine.peek(a);
        let scope = Scope { regs, mem: &m, outer: false };
        let show = |e: &str| {
            let v = expr::evaluate(d, e, Syntax::C, &scope);
            (v.type_name, v.value.unwrap_or_else(|err| panic!("{e}: {err}")))
        };
        assert_eq!(show("g.a"), ("unsigned int:3".into(), "5".into()));
        assert_eq!(show("g.c"), ("int:4".into(), "-3".into()));
        assert_eq!(show("g.d").1, "2748");
        assert_eq!(show("g.e").1, "true");
        assert_eq!(show("g.f").1, "-60");
        assert_eq!(show("g.w"), ("long:20".into(), "-70000".into()));
        assert_eq!(show("g").1, "{a = 5, b = 17, c = -3, d = 2748, e = true, f = -60, w = -70000}");
        if p == Profile::Debug {
            assert_eq!(show("s").1, "{a = 5, b = 17, c = -4, d = 291, e = true, f = -60, w = -70000}");
            assert_eq!(show("s.c * 10").1, "-40");
        }
        assert_eq!(show("g.b + g.f").1, "-43");
        // Conditions read the bits, extended by the declared type.
        for (c, want) in [("g.c == -3", true), ("g.c < 0 && g.e", true), ("g.d == 0xABC", true), ("g.f > -60", false), ("g.w == -70000", true), ("g.a == 13", false)] {
            let k = expr::compile(d, c, Syntax::C, Addr::flat(regs.pc)).unwrap_or_else(|e| panic!("{c}: {e}"));
            assert_eq!(k.eval(&regs, &m), Ok(want), "{c} ({p:?})");
        }
        // The fields of an expanded struct.
        let g = expr::evaluate(d, "g", Syntax::C, &scope);
        let (ty, place) = g.children.expect("expandable");
        let kids: Vec<(String, String)> = expr::expand(d, &ty, &place, &m).into_iter().map(|k| (k.name, k.value.unwrap())).collect();
        assert_eq!(kids[2], ("c".into(), "-3".into()));
        assert_eq!(kids[3], ("d".into(), "2748".into()));
        assert_eq!(s.finish(10_000_000).bc, 1);
    }
}

/// Build, run, and give main's value and the screen's text.
fn run_screen(src: &str, p: Profile) -> (u16, Vec<String>) {
    let b = build("t.c", src, p).unwrap_or_else(|e| panic!("{e:?}"));
    let r = zxc::run::run(&b, 200_000_000);
    assert!(r.returned, "did not return");
    let text = zxc::run::screen_text(&r.machine);
    (r.bc, text.lines().map(|l| l.trim_end().to_string()).collect())
}

#[test]
fn printf_puts_putchar_on_the_screen() {
    let src = r#"#include <stdio.h>
int main(void) {
    int n = printf("Hello %d %s!\n", -42, "world");
    n += printf("[%5d|%-5d|%05d|%x|%X]\n", 42, 42, 42, 0xbeef, 0xbeefu);
    n += printf("%#x %#o %c %% %+d % d %ld\n", 255, 8, 'Z', 5, 5, -123456789L);
    puts("puts");
    putchar('A'); putchar('B'); putchar('\n');
    n += printf("%s|%.2s|%5.1s|%-4s|\n", "", "abc", "xyz", "ab");
    n += printf("\x16\x0A\x05" "AT 10,5");
    return n;
}
"#;
    for p in [Profile::Debug, Profile::Release] {
        let (n, lines) = run_screen(src, p);
        assert_eq!(&lines[0], "Hello -42 world!");
        assert_eq!(&lines[1], "[   42|42   |00042|beef|BEEF]");
        assert_eq!(&lines[2], "0xff 010 Z % +5  5 -123456789");
        assert_eq!(&lines[3], "puts");
        assert_eq!(&lines[4], "AB");
        assert_eq!(&lines[5], "|ab|    x|ab  |");
        assert_eq!(&lines[10], "     AT 10,5");
        // Counts: 17 + 30 + 30 + 16 + 3 control codes and 7 (the AT's
        // row is 10, '\n', not a new line).
        assert_eq!(n, 17 + 30 + 30 + 16 + 10, "{p:?}");
    }
}

#[test]
fn snprintf_vsprintf_and_return_values() {
    let src = r#"#include <stdio.h>
#include <stdarg.h>
#include <string.h>
char buf[64];
static int fmt(char *out, const char *f, ...) {
    va_list ap;
    int n;
    va_start(ap, f);
    n = vsprintf(out, f, ap);
    va_end(ap);
    return n;
}
static int fmtn(char *out, int size, const char *f, ...) {
    va_list ap;
    int n;
    va_start(ap, f);
    n = vsnprintf(out, size, f, ap);
    va_end(ap);
    return n;
}
int main(void) {
    int r = 0;
    memset(buf, 'x', sizeof buf);
    if (snprintf(buf, 5, "%ld", 1234567L) != 7 || strcmp(buf, "1234") || buf[5] != 'x') return 1;
    memset(buf, 'x', sizeof buf);
    if (snprintf(buf, 0, "abc") != 3 || buf[0] != 'x') return 2;
    if (snprintf(buf, 1, "abc") != 3 || buf[0] != 0 || buf[1] != 'x') return 3;
    if (snprintf(buf, 4, "abc") != 3 || strcmp(buf, "abc")) return 4;
    if (fmt(buf, "%s-%d-%lx", "v", 7, 0xDEADBEEFUL) != 12 || strcmp(buf, "v-7-deadbeef")) return 5;
    if (fmtn(buf, 6, "%05u|%u", 42u, 65535u) != 11 || strcmp(buf, "00042")) return 6;
    if (sprintf(buf, "%p", (void *)0x5C00) != 6 || strcmp(buf, "0x5c00")) return 7;
    if (sprintf(buf, "%s", (char *)0) != 6 || strcmp(buf, "(null)")) return 8;
    if (sprintf(buf, "%hhd %hhu %hd %hu", 200, 300, -1, -1) != 15 || strcmp(buf, "-56 44 -1 65535")) return 9;
    if (sprintf(buf, "%*d|%-*d|%.*d", 4, 7, 3, 7, 3, 7) != 12 || strcmp(buf, "   7|7  |007")) return 10;
    if (sprintf(buf, "%*d|%.*d", -3, 7, -1, 7) != 5 || strcmp(buf, "7  |7")) return 11;
    if (sprintf(buf, "%.0d|%.0x|%#.0o|%#x", 0, 0, 0, 0) != 5 || strcmp(buf, "||0|0")) return 12;
    if (sprintf(buf, "%ld %li %lu", -2147483647L - 1, 2147483647L, 4294967295UL) != 33) return 13;
    if (strcmp(buf, "-2147483648 2147483647 4294967295")) return 14;
    if (sprintf(buf, "%lo %lX", 4294967295UL, 0xABCDEF01UL) != 20 || strcmp(buf, "37777777777 ABCDEF01")) return 15;
    if (sprintf(buf, "%zu %tu %jd %q%", 5u, 6u, 7L) != 7 || strcmp(buf, "5 6 7 q")) return 16;
    r = sprintf(buf, "%-+6d|%+06d|% 06d|%+.3d", 12, -12, 12, 1);
    if (r != 25 || strcmp(buf, "+12   |-00012| 00012|+001")) return 17;
    return 0;
}
"#;
    for p in [Profile::Debug, Profile::Release] {
        let (n, _) = run_screen(src, p);
        assert_eq!(n, 0, "{p:?}");
    }
}

/// Programs link only the stdio modules they use: no formatter without
/// stdio, no PRINT runtime for sprintf alone.
#[test]
fn stdio_links_only_what_is_used() {
    let has = |src: &str, label: &str| build("t.c", src, Profile::Release).unwrap().asm.lines().any(|l| l.starts_with(&format!("{label}:")));
    let plain = "int main(void) { return 1; }";
    let fmt = "#include <stdio.h>\nchar b[8]; int main(void) { return sprintf(b, \"%d\", 12); }";
    let pr = "#include <stdio.h>\nint main(void) { return printf(\"%d\", 12); }";
    let pc = "#include <stdio.h>\nint main(void) { return putchar('x'); }";
    assert!(!has(plain, "__zxc_pf_run") && !has(plain, "__zxc_pr_char"));
    assert!(has(fmt, "__zxc_pf_run") && !has(fmt, "__zxc_pr_char"));
    assert!(has(pr, "__zxc_pf_run") && has(pr, "__zxc_pr_char"));
    assert!(has(pc, "__zxc_pr_char"));
    let size = |src: &str| -> usize { build("t.c", src, Profile::Release).unwrap().image().iter().map(|(_, d)| d.len()).sum() };
    let (s0, s1, s2) = (size(plain), size(fmt), size(pr));
    println!("image bytes: plain {s0}, sprintf {s1}, printf {s2}");
    assert!(s1 - s0 < 1100 && s2 - s0 < 2400, "{s0} {s1} {s2}");
}

/// A tiny xorshift for the generated formats.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[self.below(v.len() as u64) as usize]
    }
}

/// One random conversion with its argument expressions, the same on a
/// 16-bit and a 32/64-bit C: only defined combinations, values in the
/// range both have.
fn conversion(r: &mut Rng) -> (String, Vec<String>) {
    let conv = r.pick(&["d", "i", "u", "x", "X", "o", "c", "s", "%", "d", "x"]);
    if conv == "%" {
        return ("%%".into(), Vec::new());
    }
    let numeric = !matches!(conv, "c" | "s");
    let mut f = String::from("%");
    let mut args = Vec::new();
    for flag in ["-", "0", "+", " ", "#"] {
        let ok = match flag {
            "0" => numeric,
            "#" => matches!(conv, "x" | "X" | "o"),
            _ => true,
        };
        if ok && r.below(4) == 0 {
            f.push_str(flag);
        }
    }
    match r.below(4) {
        0 => {}
        1 => {
            f.push('*');
            args.push(format!("{}", r.below(25) as i64 - 12));
        }
        _ => f.push_str(&format!("{}", r.below(13))),
    }
    if conv != "c" {
        match r.below(4) {
            0 => f.push_str(&format!(".{}", r.below(9))),
            1 => {
                f.push_str(".*");
                args.push(format!("{}", r.below(12) as i64 - 3));
            }
            2 => f.push('.'),
            _ => {}
        }
    }
    let len = if numeric { r.pick(&["", "", "l", "h", "hh"]) } else { "" };
    f.push_str(len);
    f.push_str(conv);
    let signed = matches!(conv, "d" | "i");
    let small = [0u64, 1, 7, 9, 10, 15, 16, 99, 127, 128, 255, 256, 1000, 4095, 32767, 32768, 65535];
    let v = if r.below(2) == 0 { small[r.below(small.len() as u64) as usize] } else { r.next() };
    let arg = match (conv, len, signed) {
        ("c", _, _) => format!("{}", 32 + r.below(95)),
        ("s", _, _) => format!("\"{}\"", r.pick(&["", "a", "hello", "Spectrum 48K", "%d"])),
        (_, "l", true) => {
            let x = (v as u32) as i32;
            if x == i32::MIN { "(-2147483647L - 1)".into() } else { format!("{x}L") }
        }
        (_, "l", false) => format!("{}UL", v as u32),
        (_, _, true) => {
            let x = (v as u16) as i16;
            if x == i16::MIN { "(-32767 - 1)".into() } else { format!("{x}") }
        }
        _ => format!("{}u", v as u16),
    };
    args.push(arg);
    (f, args)
}

/// A program that formats `n` random conversions (several per call) into
/// `out` with sprintf.
fn sprintf_program(seed: u64, n: usize) -> String {
    let mut r = Rng(seed | 1);
    let mut body = String::new();
    let mut i = 0;
    while i < n {
        let k = 1 + r.below(3) as usize;
        let mut f = String::new();
        let mut args = Vec::new();
        for _ in 0..k {
            let (c, a) = conversion(&mut r);
            f.push_str(&c);
            f.push_str(r.pick(&["|", " ", "", "<>"]));
            args.extend(a);
        }
        let a = if args.is_empty() { String::new() } else { format!(", {}", args.join(", ")) };
        body.push_str(&format!("    p += sprintf(p, \"{f}\"{a});\n    *p++ = '\\n';\n"));
        i += k;
    }
    format!("#include <stdio.h>\nchar out[12000];\nint main(void) {{\n    char *p = out;\n{body}    *p = 0;\n    return (int)(p - out);\n}}\n")
}

fn host_output(cc: &str, dir: &Path, name: &str, text: &str) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let src = dir.join(format!("{name}.c"));
    let wrap = dir.join(format!("{name}_main.c"));
    let exe = dir.join(name);
    std::fs::write(&src, text).map_err(|e| e.to_string())?;
    std::fs::write(&wrap, "#undef main\n#include <stdio.h>\nextern char out[];\nint zxc_main(void);\nint main(void){zxc_main();fputs(out,stdout);return 0;}\n").map_err(|e| e.to_string())?;
    let o = Command::new(cc)
        .args(["-std=gnu99", "-w", "-O1", "-funsigned-char", "-Dmain=zxc_main", "-o"])
        .arg(&exe)
        .arg(&src)
        .arg(&wrap)
        .output()
        .map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(format!("host compile: {}", String::from_utf8_lossy(&o.stderr)));
    }
    let r = Command::new(&exe).output().map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&r.stdout).into_owned())
}

/// sprintf of random conversions (flags, widths, precisions, * and the
/// length modifiers) gives the host C library's text.
#[test]
fn sprintf_matches_the_host_c_library() {
    let Some(cc) = host_cc() else {
        eprintln!("no host C compiler: skipped");
        return;
    };
    let dir = scratch("m6-sprintf");
    let mut total = 0;
    for seed in [1u64, 2, 3, 4] {
        let text = sprintf_program(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15), 150);
        let want = host_output(&cc, &dir, &format!("fmt{seed}"), &text).unwrap();
        for p in [Profile::Release, Profile::Debug] {
            let b = build("fmt.c", &text, p).unwrap_or_else(|e| panic!("{e:?}"));
            let r = zxc::run::run(&b, 400_000_000);
            assert!(r.returned, "seed {seed}: did not return");
            let a = b.symbol("_out").unwrap();
            let got: Vec<u8> = (0..r.bc).map(|i| r.machine.peek(a.wrapping_add(i))).collect();
            let got = String::from_utf8_lossy(&got).into_owned();
            if got != want {
                let (g, w): (Vec<&str>, Vec<&str>) = (got.lines().collect(), want.lines().collect());
                let k = (0..g.len().max(w.len())).find(|&i| g.get(i) != w.get(i)).unwrap();
                let call = text.lines().filter(|l| l.contains("sprintf")).nth(k).unwrap_or("?");
                panic!("seed {seed} {p:?}: line {k}: zxc {:?}, host {:?}\n{call}", g.get(k), w.get(k));
            }
        }
        total += want.lines().count();
    }
    println!("{total} sprintf calls agree with {cc}");
}

/// zxc_c::fuzz::generate_m6 programs (bit-fields, designated
/// initialisers) in both profiles on the emulated Spectrum, against the
/// IR interpreter and the host C compiler.
fn check_m6(seed: u64, src: &str, cc: Option<&str>) -> Result<(), String> {
    let mut want: Option<u16> = None;
    for p in [Profile::Debug, Profile::Release] {
        let b = build(&format!("m6fuzz{seed}.c"), src, p).map_err(|e| format!("{p:?} compile: {}", e.join("; ")))?;
        let i = run_interp(&b).map_err(|e| format!("{p:?} interpreter: {e}"))?;
        let m = run_machine(&b, 100_000_000).map_err(|e| format!("{p:?} machine: {e}"))?;
        if m != i || want.is_some_and(|w| w != m) {
            return Err(format!("{p:?}: machine {m}, interpreter {i}, other profile {want:?}"));
        }
        want = Some(m);
    }
    if let Some(cc) = cc {
        let h = run_host(cc, &scratch("m6-fuzz-host"), &format!("m{seed}"), src)?;
        if Some(h) != want {
            return Err(format!("host {h}, zxc {want:?}"));
        }
    }
    Ok(())
}

fn fuzz_m6(seeds: std::ops::Range<u64>, threads: u64) {
    let cc = host_cc();
    let fails = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for t in 0..threads {
            let (cc, fails, seeds) = (cc.as_deref(), &fails, seeds.clone());
            s.spawn(move || {
                for seed in seeds.filter(|x| x % threads == t) {
                    let src = zxc_c::fuzz::generate_m6(seed);
                    if let Err(e) = check_m6(seed, &src, cc) {
                        let kind = e.split(':').next().unwrap_or("").to_string();
                        let small = zxc_c::fuzz::reduce(&src, &mut |x: &str| check_m6(seed, x, cc).is_err_and(|e2| e2.split(':').next().unwrap_or("") == kind));
                        fails.lock().unwrap().push(format!("seed {seed}: {e}\nreduced program:\n{small}"));
                    }
                }
            });
        }
    });
    let fails = fails.into_inner().unwrap();
    println!("{} M6 seeds, {} failures, host compiler: {cc:?}", seeds.end - seeds.start, fails.len());
    assert!(fails.is_empty(), "{} failures; first:\n{}", fails.len(), fails[0]);
}

#[test]
fn fuzz_m6_on_the_machine() {
    fuzz_m6(0..150, 2);
}

#[test]
#[ignore = "long: 3,000 M6 seeds on the machine (run with --ignored)"]
fn fuzz_m6_on_the_machine_long() {
    fuzz_m6(1000..4000, 4);
}
