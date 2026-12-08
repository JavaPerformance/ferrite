//! M12b step 1 (`--next`, switches `call-save` and `stack-args`;
//! `ZXC_NEXT_EXTRA=no-call-save,no-stack-args` takes them out): cheaper
//! function calls.
//!
//! * `call-save`: a value needed soon after a call is pushed across it
//!   and popped into a pair the call leaves free, instead of written to
//!   its home and read back.
//! * `stack-args`: a static frame's stack parameters are copied in with
//!   `exx ... ldir ... exx` instead of saving and restoring four pairs.
//!
//! The exact code of small cases, and generated programs full of calls
//! (values live across them, stack arguments, bytes and words, calls in
//! loops and conditions) run on the machine against the IR interpreter.
//! Every test of this binary sets the same switches (the variable is read
//! when a program is compiled).

mod common;
use common::*;
use zxc::Profile;

fn on() {
    unsafe { std::env::set_var("ZXC_NEXT_EXTRA", "call-save,stack-args") };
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

/// A word needed right after a call that changes every pair (its
/// multiply): `push hl / ... / call / pop de`, no store to its home and
/// no reload.
#[test]
fn a_word_is_pushed_across_a_call() {
    on();
    let src = "unsigned acc;\n\
               __attribute__((noinline)) unsigned g(unsigned x) { acc = acc * x + 1; return x * 3; }\n\
               __attribute__((noinline)) unsigned f(unsigned a, unsigned b) { unsigned t = a * 5 + b; unsigned u = g(a); return t + u; }\n\
               int main(void) { acc = 1; return f(acc + 3, 7) + acc; }\n";
    let b = check("cs1.c", src);
    let f = body(&b.asm, "_f");
    let call = f.iter().position(|l| l == "call _g").unwrap_or_else(|| panic!("no call:\n{}", f.join("\n")));
    assert!(f[..call].iter().any(|l| l.starts_with("push ")), "no push before the call:\n{}", f.join("\n"));
    assert!(f[call + 1].starts_with("pop "), "no pop after the call:\n{}", f.join("\n"));
    assert!(!f.iter().any(|l| l.contains("(__f_f")), "t still goes through its home:\n{}", f.join("\n"));
}

/// A byte in A needed right after a call: `push af`, popped into a pair
/// (the call's byte result comes back in A).
#[test]
fn a_byte_is_pushed_across_a_call() {
    on();
    let src = "unsigned char acc;\n\
               unsigned w16;\n\
               __attribute__((noinline)) unsigned char g(unsigned char x) { w16 = w16 * 3 + x; acc ^= (unsigned char)(w16 >> 3); return x + 9; }\n\
               __attribute__((noinline)) unsigned char f(unsigned char a) { unsigned char t = a * 3 + acc; unsigned char u = g(a); return t ^ u; }\n\
               int main(void) { acc = 5; return f(acc + 3) + acc; }\n";
    let b = check("cs2.c", src);
    let f = body(&b.asm, "_f");
    let call = f.iter().position(|l| l == "call _g").unwrap_or_else(|| panic!("no call:\n{}", f.join("\n")));
    assert!(f[..call].iter().any(|l| l.starts_with("push ")), "no push before the call:\n{}", f.join("\n"));
    assert!(f[call + 1].starts_with("pop ") && f[call + 1] != "pop af", "not popped into a pair:\n{}", f.join("\n"));
    assert!(!f.iter().any(|l| l.contains("(__f_f")), "t still goes through its home:\n{}", f.join("\n"));
}

/// A value needed only after a further call stays as it was (a home
/// store: pushed, it would be written back at the next call anyway);
/// the one the next statement uses is pushed.
#[test]
fn a_value_used_after_another_call_is_not_pushed() {
    on();
    let src = "unsigned acc;\n\
               __attribute__((noinline)) unsigned g(unsigned x) { acc += x; return x * 3; }\n\
               __attribute__((noinline)) unsigned f(unsigned a) { unsigned t = a * 5; g(a); g(a + 1); return t; }\n\
               int main(void) { acc = 1; return f(acc + 3) + acc; }\n";
    let b = check("cs3.c", src);
    let f = body(&b.asm, "_f");
    let first = f.iter().position(|l| l == "call _g").unwrap();
    // t (a * 5) goes home before the first call, a (needed for a + 1) is
    // pushed across it
    assert_eq!(f[..first].iter().filter(|l| l.starts_with("push ")).count(), 1, "{}", f.join("\n"));
    assert!(f[..first].iter().any(|l| l.starts_with("ld (__f_f),")), "{}", f.join("\n"));
    assert!(f[first + 1].starts_with("pop "), "{}", f.join("\n"));
    assert!(f.iter().filter(|l| l.contains("(__f_f")).count() == 2, "{}", f.join("\n"));
}

/// A callee that keeps BC (its IPRA set): the value moves there (`ld
/// b,h / ld c,l`), no push and no home store.
#[test]
fn a_value_moves_to_a_pair_the_callee_keeps() {
    on();
    let src = "__attribute__((noinline)) unsigned g(unsigned x) { return x + 1; }\n\
               __attribute__((noinline)) unsigned f(unsigned a) { unsigned t = a * 5; unsigned u = g(a); return t ^ u; }\n\
               int main(void) { volatile unsigned k = 1234; return f(k); }\n";
    let b = check("cs4.c", src);
    let f = body(&b.asm, "_f");
    let call = f.iter().position(|l| l == "call _g").unwrap_or_else(|| panic!("no call:\n{}", f.join("\n")));
    assert!(!f.iter().any(|l| l.starts_with("push ") || l.contains("(__f_f")), "{}", f.join("\n"));
    assert!(f[..call].iter().any(|l| l == "ld b,h") && f[..call].iter().any(|l| l == "ld c,l"), "{}", f.join("\n"));
}

/// The same around a runtime helper (`__zxc_mul16`): pushed across it.
#[test]
fn a_value_is_pushed_across_a_helper() {
    on();
    let src = "__attribute__((noinline)) unsigned f(unsigned a, unsigned b) { unsigned t = a + b; unsigned u = a * b; return (t ^ u) + t; }\n\
               int main(void) { volatile unsigned k = 1234, m = 77; return f(k, m); }\n";
    let b = check("cs5.c", src);
    let f = body(&b.asm, "_f");
    let call = f.iter().position(|l| l == "call __zxc_mul16").unwrap_or_else(|| panic!("no call:\n{}", f.join("\n")));
    assert!(f[..call].iter().any(|l| l.starts_with("push ")), "{}", f.join("\n"));
    assert!(f[call + 1].starts_with("pop "), "{}", f.join("\n"));
    assert!(!f.iter().any(|l| l.contains("(__f_f")), "{}", f.join("\n"));
}

/// Stack parameters of a static frame: `exx`, the LDIR copy, `exx`; no
/// pair saved or restored, the register arguments intact.
#[test]
fn stack_parameters_are_copied_under_exx() {
    on();
    let src = "__attribute__((noinline)) unsigned h(unsigned char a, unsigned b, unsigned c, unsigned d, unsigned char e) { return a + b * 3 - c + (d ^ e); }\n\
               int main(void) { volatile unsigned char k = 7; return h(k, 1000, 33, 0x5A5A, k + 1); }\n";
    let b = check("sa1.c", src);
    let h = body(&b.asm, "_h");
    assert_eq!(&h[..7], ["exx", "ld hl,2", "add hl,sp", "ld de,__f_h", "ld bc,4", "ldir", "exx"], "{}", h.join("\n"));
    assert!(!h.iter().any(|l| l == "push af" || l == "pop af"), "{}", h.join("\n"));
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

/// A program of small functions that call each other with one to six
/// arguments (bytes and words, the later ones on the stack), the values
/// of expressions kept across calls, calls in loops and conditions.
fn program(r: &mut Rng) -> String {
    let ty = |r: &mut Rng| if r.below(2) == 0 { "u8" } else { "u16" };
    let mut s = String::from("typedef unsigned char u8; typedef unsigned int u16;\nu16 g0; u8 g1;\n");
    let nf = 3 + r.below(4) as usize;
    let mut sigs: Vec<(String, Vec<&str>)> = Vec::new();
    for k in 0..nf {
        let np = 1 + r.below(6) as usize;
        let ps: Vec<&str> = (0..np).map(|_| ty(r)).collect();
        let ret = ty(r);
        let params: Vec<String> = ps.iter().enumerate().map(|(i, t)| format!("{t} p{i}")).collect();
        s += &format!("__attribute__((noinline)) {ret} f{k}({}) {{\n", params.join(", "));
        let p = |r: &mut Rng| format!("p{}", r.below(np as u64));
        s += &format!("    {ret} t = {} * {} + {};\n", p(r), 1 + r.below(9), p(r));
        s += &format!("    u8 b = (u8)({} ^ {});\n", p(r), r.below(256));
        // calls of earlier functions, the locals live across them
        for _ in 0..1 + r.below(3) {
            if k == 0 {
                s += &format!("    g0 += {}; g1 ^= b;\n", p(r));
                continue;
            }
            let (j, js) = {
                let j = r.below(k as u64) as usize;
                (j, sigs[j].1.clone())
            };
            let args: Vec<String> = js
                .iter()
                .map(|_| match r.below(4) {
                    0 => "t".to_string(),
                    1 => "b".to_string(),
                    2 => p(r),
                    _ => format!("{}", r.below(300)),
                })
                .collect();
            let call = format!("f{j}({})", args.join(", "));
            s += &match r.below(7) {
                5 => format!("    {{ u16 v = t + b; t = t * ({} | 1) + v / (b | 1); b ^= (u8)(v % 7); }}\n    t += {call};\n", p(r)),
                6 => format!("    {{ u8 c = b + 1; u16 w = t * c; t = w - {call} + (w >> 3) + c; }}\n"),
                0 => format!("    t = t + {call} + b;\n"),
                1 => format!("    b ^= (u8){call};\n    t += b;\n"),
                2 => format!("    if ({call} > {}) t -= b; else t ^= {};\n", r.below(400), p(r)),
                3 => format!("    for (u8 i = 0; i < {}; i++) t += {call} ^ i;\n", 1 + r.below(3)),
                _ => format!("    {{ u16 v = t * 3; v += {call}; t = v - b; }}\n"),
            };
        }
        s += &format!("    g0 += t; g1 += b;\n    return t + b + {};\n}}\n", p(r));
        sigs.push((ret.to_string(), ps));
    }
    s += "int main(void) {\n    u16 s = 0;\n";
    for k in 0..nf {
        let args: Vec<String> = sigs[k].1.iter().map(|_| format!("{}", r.below(500))).collect();
        s += &format!("    s += f{k}({});\n", args.join(", "));
    }
    s += "    return s + g0 + g1;\n}\n";
    s
}

#[test]
fn programs_with_calls_match_the_interpreter() {
    on();
    let seeds: u64 = std::env::var("ZXC_M12B_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    let mut copies = 0;
    for seed in 0..seeds {
        let mut r = Rng(seed * 7919 + 17);
        let src = program(&mut r);
        let b = check(&format!("m12b_{seed}.c"), &src);
        copies += b.asm.contains("exx") as u32;
    }
    assert!(copies as u64 * 4 >= seeds, "stack parameters in only {copies} of {seeds} programs");
}
