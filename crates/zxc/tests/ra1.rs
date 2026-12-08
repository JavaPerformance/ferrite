//! Register allocation, round 1 (`--next` defaults; `ZXC_NEXT_EXTRA=ra1`
//! turns all three on in any release build, `no-ra1` or `no-ptr-chain`,
//! `no-fold-load`, `no-lazy-phi` take them out):
//!
//! * `ptr-chain` (zxc-ir `passes/chain.rs`): `p + K2` after `p + K1` in a
//!   block is computed from `p + K1` when `p` dies there, so the pointer
//!   steps in place and frees a pair;
//! * `fold-load` (isel.rs `plan_folds`, `fold_alu`): a byte loaded once
//!   and used once by an 8-bit ALU instruction, with only loads in
//!   between, is read by that instruction as `(hl)`, `(ix+d)` or
//!   `(iy+d)`; a commutative operand already in A that dies stays there;
//! * `lazy-phi` (isel.rs `lazy_bytes`): `(hi << 8) | lo` of loop-carried
//!   bytes is `ld h,b / ld l,c`.
//!
//! The exact code of the benchmark's blit loop, and generated programs
//! (loads and stores through overlapping pointers, struct loops through
//! IY, local arrays in IX frames, offsets chained) run on the machine
//! against the IR interpreter. Every test of this binary sets the same
//! switches (the variable is read when a program is compiled).

mod common;
use common::*;
use zxc::Profile;

fn on() {
    unsafe { std::env::set_var("ZXC_NEXT_EXTRA", "ra1,loop-iy,loop-ra-rom") };
}

/// The instructions of one function in the listing (comments and labels
/// left out), lower case, single-spaced.
fn body(asm: &str, f: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for l in asm.lines() {
        let t = l.trim();
        if t.ends_with(':') && !t.starts_with('.') {
            inside = t == format!("{f}:");
            continue;
        }
        if !inside || t.is_empty() || t.starts_with(';') || t.ends_with(':') {
            continue;
        }
        let t = t.split(';').next().unwrap().trim();
        out.push(t.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase());
    }
    out
}

fn check(name: &str, src: &str) -> zxc::Build {
    let d = build(name, src, Profile::Debug).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
    let want = run_interp(&d).unwrap_or_else(|e| panic!("{name}: {e}\n{src}"));
    let b = build(name, src, Profile::Release).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
    let got = run_machine(&b, 50_000_000).unwrap_or_else(|e| panic!("{name}: {e}\n{src}\n{}", b.asm));
    assert_eq!(got, want, "{name}: machine vs interpreter\n{src}\n{}", b.asm);
    b
}

/// The benchmark's blit twin: the row loop reads the mask and the
/// graphics as ALU operands, steps both pointers in place, builds the
/// screen address from the two loop-carried bytes with two moves, and
/// keeps nothing but the row counter in the frame.
#[test]
fn the_blit_loop_is_close_to_the_hand_written_one() {
    on();
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/bench/c/blit_step.c")).unwrap();
    let b = check("blit_step.c", &src);
    assert_eq!(run_machine(&b, 50_000_000).unwrap(), 7400);
    let f = body(&b.asm, "_blit");
    let text = f.join("\n");
    assert_eq!(f.iter().filter(|l| *l == "and (hl)").count(), 3, "{text}");
    assert_eq!(f.iter().filter(|l| *l == "or (hl)").count(), 3, "{text}");
    let hb = f.iter().position(|l| l == "ld h,b").unwrap_or_else(|| panic!("no ld h,b:\n{text}"));
    assert_eq!(f[hb + 1], "ld l,c", "{text}");
    // in the loop (from the address built to the latch): the counter only
    let frame: Vec<&String> = f[hb..].iter().filter(|l| l.contains("(__f_blit")).collect();
    assert!(frame.len() <= 2, "frame traffic in the loop: {frame:?}\n{text}");
}

/// A struct walked through IY: the fields are ALU operands `(iy+d)`.
#[test]
fn fields_through_iy_are_alu_operands() {
    on();
    let src = "typedef unsigned char u8;\n\
               struct e { u8 a, b, c, d; } ents[6];\n\
               __attribute__((noinline)) u8 walk(u8 n) {\n\
                   u8 acc = 0;\n\
                   struct e *p = ents;\n\
                   for (u8 i = 0; i < n; i++, p++) { acc = (u8)(acc + p->a) ^ p->c; p->b = acc; }\n\
                   return acc;\n\
               }\n\
               int main(void) { for (u8 k = 0; k < 6; k++) { ents[k].a = k * 7 + 1; ents[k].c = k * 13; } return walk(6) + ents[3].b; }\n";
    let b = check("iyf.c", src);
    let f = body(&b.asm, "_walk");
    assert!(f.iter().any(|l| l.starts_with("add a,(iy+")), "{}", f.join("\n"));
    assert!(f.iter().any(|l| l.starts_with("xor (iy+")), "{}", f.join("\n"));
}

/// A load is not moved past a store that may change the byte: `*d` is
/// read before `*q = 9` even when the sum comes after it.
#[test]
fn a_store_between_keeps_the_load() {
    on();
    let src = "typedef unsigned char u8;\n\
               u8 buf[8];\n\
               __attribute__((noinline)) u8 f(u8 *d, u8 *q, u8 k) { u8 x = *d; *q = 9; return (u8)(k + x); }\n\
               int main(void) { buf[2] = 40; return f(buf + 2, buf + 2, 3) * 256 + buf[2]; }\n";
    let b = check("st.c", src);
    assert_eq!(run_machine(&b, 1_000_000).unwrap(), 43 * 256 + 9);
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

/// A program of byte loops through pointers that may overlap (loads,
/// stores and ALU operations in random orders, the source stepped by a
/// constant), a struct loop, and a recursive function with a local
/// array (an IX frame).
fn program(r: &mut Rng) -> String {
    let ops = ["+", "-", "&", "|", "^"];
    let mut s = String::from("typedef unsigned char u8; typedef unsigned int u16;\nu8 buf[96];\nstruct e { u8 a, b, c, d; } ents[6];\n");
    let nf = 2 + r.below(3) as usize;
    for k in 0..nf {
        let step = 1 + r.below(3);
        s += &format!("__attribute__((noinline)) u8 f{k}(const u8 *s, u8 *d, u8 n) {{\n    u8 acc = {};\n    for (u8 i = 0; i < n; i++) {{\n", r.below(256));
        for _ in 0..1 + r.below(4) {
            let o = |r: &mut Rng| ops[r.below(5) as usize];
            let k1 = r.below(step + 1);
            let k2 = r.below(step + 1);
            s += &match r.below(8) {
                0 => format!("        *d = (u8)((*d {} s[{k1}]) {} s[{k2}]);\n", o(r), o(r)),
                1 => format!("        acc = (u8)(acc {} s[{k1}]);\n", o(r)),
                2 => format!("        acc = (u8)(s[{k1}] {} *d);\n", o(r)),
                3 => format!("        d[{}] = (u8)(s[{k1}] {} acc);\n", r.below(2), o(r)),
                4 => format!("        acc = (u8)(acc + (u8)(s[{k1}] - s[{k2}]));\n"),
                5 => format!("        if ((u8)(s[{k1}] {} acc) > {}) acc ^= {};\n", o(r), r.below(256), r.below(256)),
                6 => format!("        {{ u8 x = *d; *d = (u8)(acc + {}); acc = (u8)(acc {} x); }}\n", r.below(9), o(r)),
                _ => format!("        acc = (u8)((acc {} *d) {} s[{k1}]);\n        *d = (u8)(acc {} s[{k2}]);\n", o(r), o(r), o(r)),
            };
        }
        s += &format!("        s += {step};\n        d++;\n    }}\n    return acc;\n}}\n");
    }
    // a struct loop (IY) and a recursive function (IX frame)
    let o = |r: &mut Rng| ops[r.below(5) as usize];
    s += &format!(
        "__attribute__((noinline)) u8 walk(u8 n) {{\n    u8 acc = 1;\n    struct e *p = ents;\n    for (u8 i = 0; i < n; i++, p++) {{\n        acc = (u8)((acc {} p->a) {} p->c);\n        p->b = (u8)(p->d {} acc);\n    }}\n    return acc;\n}}\n",
        o(r),
        o(r),
        o(r)
    );
    s += &format!(
        "u8 rec(u8 n) {{\n    u8 loc[4];\n    loc[0] = n; loc[1] = (u8)(n * 3); loc[2] = buf[n]; loc[3] = (u8)(n {} 5);\n    if (n == 0) return loc[3];\n    u8 t = (u8)((loc[0] {} loc[2]) {} loc[1]);\n    return (u8)(t + rec(n - 1) {} loc[3]);\n}}\n",
        o(r),
        o(r),
        o(r),
        o(r)
    );
    s += "int main(void) {\n    u16 t = 0;\n    for (u8 k = 0; k < 96; k++) buf[k] = (u8)(k * 37 + 11);\n";
    s += "    for (u8 k = 0; k < 6; k++) { ents[k].a = k * 7 + 1; ents[k].c = k * 13; ents[k].d = k ^ 0x5A; }\n";
    for k in 0..nf {
        let (a, b, n) = (r.below(40), r.below(40), 1 + r.below(12));
        s += &format!("    t += f{k}(buf + {a}, buf + {b}, {n});\n");
    }
    s += &format!("    t += walk({}) + rec(4);", 1 + r.below(6));
    s += "\n    for (u8 k = 0; k < 96; k++) t += buf[k] * (u16)(k + 1);\n    for (u8 k = 0; k < 6; k++) t += ents[k].b;\n    return t;\n}\n";
    s
}

#[test]
fn generated_programs_match_the_interpreter() {
    on();
    let seeds: u64 = std::env::var("ZXC_RA1_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    let (mut folds, mut mem) = (0u64, 0u64);
    for seed in 0..seeds {
        let mut r = Rng(seed * 7919 + 29);
        let src = program(&mut r);
        let b = check(&format!("ra1_{seed}.c"), &src);
        folds += ["(hl)", "(iy+", "(ix+"].iter().any(|m| b.asm.lines().any(|l| {
            let t = l.trim().to_ascii_lowercase();
            ["and ", "or ", "xor ", "sub ", "add a,"].iter().any(|p| t.starts_with(p)) && t.contains(m)
        })) as u64;
        mem += b.asm.contains("(iy+") as u64;
    }
    assert!(folds * 2 >= seeds, "ALU memory operands in only {folds} of {seeds} programs");
    assert!(mem * 2 >= seeds, "IY in only {mem} of {seeds} programs");
}
