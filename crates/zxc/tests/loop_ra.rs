//! M9 round 2 `loop-ra` (`ZXC_NEXT_EXTRA=loop-ra`, `loop-iy`, `loop-freq`;
//! opt-in): a loop's struct or array pointer kept in IY for the whole
//! loop, and block weights from estimated executions. Generated loop
//! programs (struct fields read, written and incremented through the
//! loop's pointer, calls that take the pointer, early returns, `continue`,
//! a word array walked by a pointer, a nested loop), each built with the
//! switch on and run on the machine (interrupts off: `loop-ra-rom` lets
//! the ROM runtime use IY) against the debug build in the IR interpreter.

mod common;
use common::*;
use zxc::Profile;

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

fn program(r: &mut Rng) -> String {
    let nf = 4 + r.below(8) as usize;
    let mut s = String::from("typedef unsigned char u8; typedef unsigned int u16;\nstruct e { ");
    for f in 0..nf {
        s += &format!("{} f{f}; ", if r.below(4) == 0 { "u16" } else { "u8" });
    }
    s += "};\nstruct e ents[6];\nu16 sum;\n";
    s += "static void poke(struct e *p, u8 v) { p->f0 += v; sum += p->f1; }\n";
    s += "static u8 walk(u8 n) {\n    struct e *p = &ents[1];\n    for (u8 i = 1; i < n; i++, p++) {\n";
    for _ in 0..8 + r.below(12) {
        let f = r.below(nf as u64);
        let g = r.below(nf as u64);
        s += &match r.below(9) {
            0 => format!("        p->f{f}++;\n"),
            1 => format!("        p->f{f} = p->f{g} + i;\n"),
            2 => format!("        if (p->f{f} > {}) p->f{g} -= 3;\n", r.below(200)),
            3 => format!("        sum += p->f{f};\n"),
            4 => format!("        if (p->f{f} == {}) poke(p, i);\n", r.below(8)),
            5 => format!("        if (p->f{f} & 1) continue;\n"),
            6 => format!("        if (sum > {}) return i;\n", 500 + r.below(3000)),
            7 => format!("        p->f{f} ^= p->f{g};\n"),
            _ => format!("        if (!--p->f{f}) p->f{g} = {};\n", r.below(9)),
        };
    }
    s += "    }\n    return 0;\n}\n";
    // a word array walked by a pointer (2-byte step), with a call
    s += "u16 words[8];\nstatic u16 twice(u16 *w) { return *w + *w; }\n";
    s += &format!("static u16 sweep(void) {{\n    u16 *w = &words[1];\n    u16 t = 0;\n    for (u8 i = 0; i < 6; i++, w++) {{\n        t += *w;\n        if (*w & {}) t ^= twice(w);\n        w[0] = t + i;\n        if (t > {}) break;\n    }}\n    return t;\n}}\n", 1 + r.below(7), 2000 + r.below(20000));
    // nested: an inner loop over the entities inside an outer counter loop
    s += "static u8 nest(u8 m) {\n    u8 c = 0;\n    for (u8 j = 0; j < m; j++) {\n        struct e *q = &ents[0];\n        for (u8 k = 0; k < 6; k++, q++) {\n            if (q->f1 > j) c++;\n            q->f0 ^= j;\n        }\n    }\n    return c;\n}\n";
    s += "int main(void) {\n    for (u8 k = 0; k < 6; k++) {\n";
    for f in 0..nf {
        s += &format!("        ents[k].f{f} = k * {} + {};\n", 1 + r.below(13), r.below(50));
    }
    s += &format!("        words[k] = k * {} + {};\n", 100 + r.below(900), r.below(5000));
    s += "    }\n    u16 t = 0;\n    for (u8 j = 0; j < 7; j++) t += walk(6) + sum;\n    t += sweep() + nest(3);\n    return t + sum;\n}\n";
    s
}

#[test]
fn loop_ra_programs_match_the_interpreter() {
    // (every test of this binary wants the same value)
    unsafe { std::env::set_var("ZXC_NEXT_EXTRA", "loop-ra,loop-ra-rom") };
    let seeds: u64 = std::env::var("ZXC_LOOP_RA_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(150);
    let mut used = 0;
    for seed in 0..seeds {
        let mut r = Rng(seed * 7919 + 13);
        let src = program(&mut r);
        let name = format!("lra{seed}.c");
        let d = build(&name, &src, Profile::Debug).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
        let want = run_interp(&d).unwrap_or_else(|e| panic!("{name}: {e}\n{src}"));
        let b = build(&name, &src, Profile::Release).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
        used += b.asm.contains("(iy+") as u32;
        let got = run_machine(&b, 50_000_000).unwrap_or_else(|e| panic!("{name}: {e}\n{src}\n{}", b.asm));
        assert_eq!(got, want, "{name}: machine (loop-ra) vs interpreter\n{src}\n{}", b.asm);
    }
    assert!(used as u64 * 2 >= seeds, "loop-ra used IY in only {used} of {seeds} programs");
}
