//! M10a `djnz` (in `--next`; `ZXC_NEXT_EXTRA=no-djnz` takes it out): counted loops
//! reversed to count down to zero (zxc-ir `passes::reverse`), the zero
//! test taken from the decrement's flags, the counter in B and the loop
//! closed with DJNZ. Generated programs (byte loops counted up with `<`
//! and `!=`, from and to random constants, the index used on rare paths
//! (call arguments, stores), after the loop (`break`, early `return i`),
//! `continue`, calls in the body, nested loops, loops written counting
//! down, a 256-trip `!=` loop) are built with the switch on and run on the
//! machine against the debug build in the IR interpreter.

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
    let mut s = String::from("typedef unsigned char u8; typedef unsigned int u16;\n");
    s += "u8 tab[40];\nu16 sum;\nu8 seen;\n";
    s += "static void note(u8 v) { sum += v; seen ^= v; }\n";
    s += "static u8 peek(u8 k) { return tab[k % 40]; }\n";
    let nloops = 3 + r.below(4) as usize;
    for l in 0..nloops {
        let c0 = r.below(12);
        let k = c0 + 1 + r.below(30);
        let ne = r.below(4) == 0;
        let test = if ne { format!("i != {k}") } else { format!("i < {k}") };
        s += &format!("static u8 loop{l}(u8 a) {{\n    u8 x = a;\n    for (u8 i = {c0}; {test}; i++) {{\n");
        for _ in 0..2 + r.below(6) {
            let v = r.below(40);
            s += &match r.below(12) {
                0 => format!("        x += tab[{v}];\n"),
                1 => format!("        if (x & {}) note(i);\n", 1 + r.below(15)),
                2 => format!("        if (x == {}) break;\n", r.below(256)),
                3 => format!("        if (sum > {}) return i;\n", 200 + r.below(4000)),
                4 => format!("        if (x & 1) continue;\n"),
                5 => format!("        x ^= peek(x);\n"),
                6 => format!("        tab[{v}] += x;\n"),
                7 => format!("        if (x > {}) tab[{v}] = i;\n", r.below(256)),
                8 => "        note(x);\n".to_string(),
                9 => format!("        x = x * 3 + {};\n", r.below(9)),
                10 => format!("        if (!(x & {})) {{ for (u8 j = 0; j < {}; j++) x += j; }}\n", 1 + r.below(7), 1 + r.below(5)),
                _ => format!("        sum += x;\n"),
            };
        }
        s += "    }\n    return x;\n}\n";
    }
    // counted down as written, and a 256-trip loop
    s += &format!("static u8 down(u8 n) {{\n    u8 t = 0;\n    for (; n; n--) {{\n        t += tab[n % 40];\n        if (t > {}) note(n);\n    }}\n    return t;\n}}\n", r.below(256));
    s += "static u8 full(u8 a) {\n    u8 t = a;\n    u8 i = 7;\n    do { t += i ^ 0x5A; i++; } while (i != 7);\n    return t;\n}\n";
    s += "int main(void) {\n    for (u8 k = 0; k < 40; k++)\n";
    s += &format!("        tab[k] = k * {} + {};\n", 1 + r.below(13), r.below(50));
    s += "    u16 t = 0;\n";
    for l in 0..nloops {
        s += &format!("    t += loop{l}({});\n", r.below(256));
    }
    s += &format!("    t += down({}) + full({});\n", r.below(40), r.below(256));
    s += "    return t + sum + seen;\n}\n";
    s
}

#[test]
fn djnz_programs_match_the_interpreter() {
    // (every test of this binary wants the same value)
    unsafe { std::env::set_var("ZXC_NEXT_EXTRA", "djnz") };
    let seeds: u64 = std::env::var("ZXC_DJNZ_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(150);
    let mut used = 0;
    for seed in 0..seeds {
        let mut r = Rng(seed * 7919 + 17);
        let src = program(&mut r);
        let name = format!("djnz{seed}.c");
        let d = build(&name, &src, Profile::Debug).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
        let want = run_interp(&d).unwrap_or_else(|e| panic!("{name}: {e}\n{src}"));
        let b = build(&name, &src, Profile::Release).unwrap_or_else(|e| panic!("{name}: {}\n{src}", e.join("\n")));
        used += b.asm.contains("djnz") as u32;
        let got = run_machine(&b, 50_000_000).unwrap_or_else(|e| panic!("{name}: {e}\n{src}\n{}", b.asm));
        assert_eq!(got, want, "{name}: machine (djnz) vs interpreter\n{src}\n{}", b.asm);
    }
    assert!(used as u64 * 2 >= seeds, "DJNZ in only {used} of {seeds} programs");
}
