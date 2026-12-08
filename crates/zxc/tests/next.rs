//! M7.1's optimisations (`zxc --next`, on by default since M9): each
//! checked on generated programs, the `--next` build on the emulated
//! Spectrum against the unoptimised program (the debug profile's IR in
//! the interpreter: the IR passes are under test too, so the optimised
//! module is not the reference).

mod common;

use common::*;
use zxc::{Options, Profile, SourceFile};

fn next() -> Options {
    Options { profile: Profile::Release, next: true, ..Default::default() }
}

/// Checks `src`; whether `--next` changed its code.
fn check(name: &str, src: &str) -> bool {
    let reference = {
        let b = build(name, src, Profile::Debug).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
        run_interp(&b).unwrap()
    };
    let b = zxc::build_c(&[SourceFile::new(name, src)], &[], &|_, _| None, &next()).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
    let got = run_machine(&b, 200_000_000).unwrap_or_else(|e| panic!("{name}: {e}\n{src}"));
    assert_eq!(got, reference, "{name}: --next on the machine vs the debug build in the interpreter\n{src}\n{}", b.asm);
    // (ZXC_NEXT=1 puts `next` in the plain build too: nothing to compare)
    if std::env::var_os("ZXC_NEXT").is_some() {
        return true;
    }
    let off = Options { profile: Profile::Release, next: false, ..Default::default() };
    let plain = zxc::build_c(&[SourceFile::new(name, src)], &[], &|_, _| None, &off).unwrap();
    plain.asm != b.asm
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

const PRELUDE: &str = "typedef unsigned char u8; typedef signed char i8; typedef unsigned int u16; typedef int i16;\n";

/// `x op1 k1 && x op2 k2` and `||`, every operator pair, signed and
/// unsigned, bytes and words, over every byte value (words: a spread).
#[test]
fn range_compares() {
    let ops = ["<", "<=", ">", ">="];
    let mut g = Rng(7);
    let mut changed = 0;
    for case in 0..96 {
        let (t, word) = [("u8", false), ("i8", false), ("u16", true), ("i16", true)][case % 4];
        let o1 = ops[g.below(4) as usize];
        let o2 = ops[g.below(4) as usize];
        let and = g.below(2) == 0;
        let k = |g: &mut Rng| -> i64 {
            match t {
                "u8" => g.below(256) as i64,
                "i8" => g.below(256) as i64 - 128,
                "u16" => [0, 1, 255, 256, 1000, 40000, 65535][g.below(7) as usize],
                _ => [-32768, -1000, -1, 0, 1, 255, 300, 32767][g.below(8) as usize],
            }
        };
        let (k1, k2) = (k(&mut g), k(&mut g));
        let join = if and { "&&" } else { "||" };
        let lim = if word { "300" } else { "256" };
        let x = if word { "(t)(n * 223 - 29000)" } else { "(t)n" };
        let src = format!(
            "{PRELUDE}typedef {t} t;\nvolatile u8 z;\nint main(void)\n{{\n    u16 c = 0;\n    for (u16 n = 0; n < {lim}; n++) {{\n        \
             t x = {x} + z;\n        if (x {o1} ({t}){k1} {join} x {o2} ({t}){k2})\n            c += n & 7 | 1;\n    }}\n    return c;\n}}\n"
        );
        changed += check(&format!("range{case}.c"), &src) as u32;
    }
    assert!(changed > 30, "only {changed} of 96 changed");
}

/// Bytes times every constant.
#[test]
fn byte_multiplies() {
    let mut src = format!("{PRELUDE}volatile u8 z;\nint main(void)\n{{\n    u16 s = 0;\n    for (u16 n = 0; n < 256; n++) {{\n        u8 x = (u8)n + z;\n");
    for c in 0..256 {
        src += &format!("        s += (u8)(x * {c}) ^ {c};\n");
    }
    src += "    }\n    return s;\n}\n";
    assert!(check("mul8.c", &src));
}

/// Word shifts right by every count, signed and unsigned.
#[test]
fn word_shifts() {
    let mut src = format!("{PRELUDE}volatile u8 z;\nint main(void)\n{{\n    u16 s = 0;\n    for (u16 n = 0; n < 700; n++) {{\n        u16 u = n * 97 + z;\n        i16 i = (i16)u;\n");
    for c in 1..16 {
        src += &format!("        s += (u >> {c}) ^ (u16)(i >> {c}) * {};\n", c + 1);
    }
    src += "    }\n    return s;\n}\n";
    assert!(check("shifts.c", &src));
}

/// Struct arrays walked by index: element sizes, starts, steps and
/// bounds (byte and word counters, bounds near the byte's top), the
/// element's address also used after the loop, pointer bases.
#[test]
fn pointer_induction_variables() {
    let mut g = Rng(11);
    let mut changed = 0;
    for case in 0..60 {
        let size = [3, 4, 5, 7, 10, 11, 16, 33][g.below(8) as usize];
        let word = g.below(3) == 0;
        let it = if word { "u16" } else { "u8" };
        let n = if word { 1 + g.below(30) } else { 1 + g.below(254) };
        let count = (n as usize).min(4096 / size);
        let start = g.below(count as u64 / 2 + 1);
        let step = 1 + g.below(3);
        let cmp = if !word && g.below(2) == 0 { "!=" } else { "<" };
        // (`!=` needs the counter to reach the bound exactly)
        let (cmp, step) = if cmp == "!=" { ("!=", 1) } else { ("<", step) };
        let ptr = g.below(2) == 0;
        let src = format!(
            "{PRELUDE}typedef struct {{ u8 a; u16 b; u8 pad[{p}]; }} el;\nel arr[{count}];\nvolatile u8 z;\n\
             static u16 walk(el *base)\n{{\n    u16 s = 0;\n    el *last = 0;\n    for ({it} i = {start}; i {cmp} {count}; i += {step}) {{\n        \
             if ((base[i].a & 3) == 1) continue;\n        base[i].b += base[i].a + i;\n        s += base[i].b ^ base[i].pad[{pi}];\n        last = &base[i];\n    }}\n    \
             return s + (last ? last->b : 7);\n}}\n\
             int main(void)\n{{\n    for (u16 i = 0; i < {count}; i++) {{ arr[i].a = (u8)(i * 7 + z); arr[i].pad[{pi}] = (u8)i; }}\n    \
             u16 s = {call};\n    s += walk(arr);\n    return s + arr[{last}].b;\n}}\n",
            p = size - 3,
            pi = (size - 3).saturating_sub(1).min(size.saturating_sub(4)),
            call = if ptr { "walk(arr)" } else { "0" },
            last = count - 1,
        );
        let src = if size == 3 { src.replace(" u8 pad[0];", "").replace(" ^ base[i].pad[0]", "").replace(" arr[i].pad[0] = (u8)i;", "") } else { src };
        changed += check(&format!("lsr{case}.c"), &src) as u32;
    }
    assert!(changed > 30, "only {changed} of 60 changed");
}

/// The fuzz seeds (of fuzz_10000's) that `known-consts` once got wrong:
/// it took `effects`' "certainly written" for "may write", and missed
/// `set`/`res` on a register and the block moves' BC.
#[test]
fn fuzz_seeds_that_caught_known_consts() {
    for seed in [1127, 2041, 2144, 3872, 5161, 6563, 7088, 8510, 10929] {
        check(&format!("fuzz{seed}.c"), &zxc_c::fuzz::generate(seed));
    }
}
