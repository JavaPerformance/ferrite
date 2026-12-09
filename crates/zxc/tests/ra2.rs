//! Register allocation, round 2 (`--next` defaults; `ZXC_NEXT_EXTRA=ra2`
//! turns all four on in any release build, or one by name; `no-NAME`,
//! `no-ra2` and `--fno-NAME` take them out):
//!
//! * `cold-calls` (isel/ra.rs `cold_calls`): in a loop that walks a table
//!   through IY, a block that calls a function and is not run on every
//!   trip weighs an eighth in the register search, so the loop's counter
//!   and invariants keep registers and are pushed across the rare calls;
//! * `mem-ctr` (isel.rs `mem_step`): a DJNZ counter that stays in its home
//!   is decremented there (`ld hl,home / dec (hl)`, `dec (ix+d)`);
//! * `chain-walk` (isel.rs `walk_next`): `p + c` right after a word store
//!   through `p` is reached from the walked HL (`inc hl`);
//! * `jump-thread` (peep.rs `thread_jumps`): a jump to a jump goes to the
//!   final target, never growing the code.
//!
//! Exact code for each, and generated programs (counted loops with rare
//! calls, counters under register pressure in static and IX frames, word
//! fields stored through chained offsets, `continue`, `break`, switches
//! and nested ifs) run on the machine against the IR interpreter. Every
//! test of this binary sets the same switches (the variable is read when a
//! program is compiled), with those of `--next` that round 2 builds on
//! (`djnz`, `call-save`, round 1), so that they test the same code with
//! `ZXC_NEXT=0`.

mod common;
use common::*;
use zxc::Profile;

fn on() {
    unsafe { std::env::set_var("ZXC_NEXT_EXTRA", "ra2,ra1,djnz,call-save,stack-args,loop-iy,loop-ra-rom") };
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

/// One function's lines with its local labels (`.x:`), for following jumps.
fn with_labels(asm: &str, f: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for l in asm.lines() {
        let t = l.split(';').next().unwrap().trim();
        if t.ends_with(':') && !t.starts_with('.') {
            inside = t == format!("{f}:");
            continue;
        }
        if inside && !t.is_empty() {
            out.push(t.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase());
        }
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

/// The benchmark's blit twin (`mem-ctr`): no register is free across the
/// row loop, so its counter stays in the frame, but it is decremented
/// there through HL (free at the latch), not through A.
#[test]
fn the_blit_row_counter_is_decremented_in_place() {
    on();
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/bench/c/blit_step.c")).unwrap();
    let b = check("blit_step.c", &src);
    assert_eq!(run_machine(&b, 50_000_000).unwrap(), 7400);
    let f = body(&b.asm, "_blit");
    let text = f.join("\n");
    let d = f.iter().position(|l| l == "dec (hl)").unwrap_or_else(|| panic!("no dec (hl):\n{text}"));
    assert!(f[d - 1].starts_with("ld hl,__f_blit+"), "{text}");
    assert!(f[d + 1].starts_with("jr nz,"), "{text}");
    let hb = f.iter().position(|l| l == "ld h,b").unwrap();
    assert!(!f[hb..].iter().any(|l| l.starts_with("ld a,(__f_blit")), "the counter through A:\n{text}");
}

/// In an IX frame (recursion) the counter left in the frame is `dec (ix+d)`.
#[test]
fn a_counter_in_an_ix_frame_is_decremented_there() {
    on();
    let src = "typedef unsigned char u8; typedef unsigned int u16;\n\
               u8 buf[64];\n\
               u16 rec(u8 n, u8 *p, u8 *q) {\n\
                   u16 s = 0; u8 a = 1, b = 3;\n\
                   if (n == 0) return 7;\n\
                   for (u8 i = 0; i < 9; i++) { s += (u8)(*p ^ a) + (u8)(*q + b); a += *p; b ^= *q; p++; q += 2; }\n\
                   return s + rec(n - 1, p, q) + a + b;\n\
               }\n\
               int main(void) { for (u8 k = 0; k < 64; k++) buf[k] = (u8)(k * 29 + 3); return rec(2, buf, buf + 5); }\n";
    let b = check("ixc.c", src);
    let f = body(&b.asm, "_rec");
    let text = f.join("\n");
    assert!(f.iter().any(|l| l.starts_with("dec (ix")), "{text}");
}

/// `chain-walk`: two word fields stored one after the other (`p + 18`, then
/// `p + 20` chained as `(p + 18) + 2`) step HL on instead of keeping `p +
/// 18` in BC (Low Orbit's `on_actor`, round 1's +12 bytes).
#[test]
fn a_chained_word_store_walks_hl() {
    on();
    let src = "typedef struct { unsigned char ev, type; unsigned char pad[16]; unsigned hx, hy; unsigned char x; } act;\n\
               act acts[4];\n\
               __attribute__((noinline)) unsigned near(unsigned v) { return v + 3; }\n\
               __attribute__((noinline)) void on(act *a, unsigned char k)\n\
               {\n\
                   if (k) { a->hx = a->x; a->hy = 40; }\n\
                   else { a->hx = a->x + near(k - a->x); a->hy = 168; }\n\
               }\n\
               int main(void) { acts[1].x = 9; acts[2].x = 200; on(&acts[1], 0); on(&acts[2], 1); return acts[1].hx + acts[2].hy + acts[1].hy + acts[2].hx; }\n";
    let b = check("cw.c", src);
    let f = body(&b.asm, "_on");
    let text = f.join("\n");
    assert!(!f.iter().any(|l| l == "inc bc"), "{text}");
    assert_eq!(f.iter().filter(|l| *l == "inc hl").count(), 6, "{text}");
}

/// `jump-thread`: no jump of the function goes to a label whose first
/// instruction is an unconditional jump it could reach directly.
#[test]
fn no_jump_goes_to_a_jump() {
    on();
    let src = "typedef unsigned char u8;\n\
               struct e { u8 type, st, x, y; } ents[6];\n\
               u8 hits, px = 50, py = 60, inv;\n\
               __attribute__((noinline)) void die(void) { hits++; }\n\
               __attribute__((noinline)) void shoo(struct e *e) { e->st = 2; }\n\
               static u8 absd(u8 a, u8 b) { return a > b ? a - b : b - a; }\n\
               __attribute__((noinline)) void collide(void) {\n\
                   struct e *e = &ents[1];\n\
                   for (u8 n = 1; n < 6; n++, e++) {\n\
                       if (!e->type || e->st >= 3) continue;\n\
                       if (absd(px, e->x) >= 11 || absd(py, e->y) >= 11) continue;\n\
                       if (e->type == 1) shoo(e); else if (!inv) die();\n\
                   }\n\
               }\n\
               int main(void) { for (u8 k = 0; k < 6; k++) { ents[k].type = k & 1 ? 1 : 2; ents[k].x = 45 + k * 3; ents[k].y = 58 + k; }\n\
                   ents[3].type = 0; collide(); inv = 1; collide(); return hits * 100 + ents[1].st * 10 + ents[5].st; }\n";
    let b = check("jt.c", src);
    let f = with_labels(&b.asm, "_collide");
    let first = |l: &str| -> Option<&String> {
        let at = f.iter().position(|x| x == &format!("{l}:"))?;
        f[at + 1..].iter().find(|x| !x.ends_with(':'))
    };
    for l in &f {
        let Some(t) = l.split(',').next_back().filter(|_| l.starts_with("jp ") || l.starts_with("jr ")) else { continue };
        let t = t.trim_start_matches("jp ").trim_start_matches("jr ");
        if let Some(n) = first(t) {
            let uncond = (n.starts_with("jp .") || n.starts_with("jr .")) && !n.contains(',');
            // (a `jr` whose final target is out of its reach may stay)
            assert!(!uncond || l.starts_with("jr "), "{l} goes to {t}: {n}\n{}", f.join("\n"));
        }
    }
}

/// `cold-calls`: Glimmerwood 2's collide loop shape. The counter is in a
/// register (the rare calls save it), not in the frame.
#[test]
fn a_counter_with_rare_calls_keeps_its_register() {
    on();
    let src = "typedef unsigned char u8;\n\
               struct e { u8 type, st, x, y, a, b, c, d; } ents[8];\n\
               u8 hits, px = 50, py = 60, inv;\n\
               __attribute__((noinline)) void die(void) { hits++; }\n\
               __attribute__((noinline)) void shoo(struct e *e) { e->st = 2; }\n\
               static u8 absd(u8 a, u8 b) { return a > b ? a - b : b - a; }\n\
               __attribute__((noinline)) void collide(void) {\n\
                   struct e *e = &ents[1];\n\
                   u8 x = px, y = py;\n\
                   for (u8 n = 1; n < 8; n++, e++) {\n\
                       if (!e->type || e->st >= 3) continue;\n\
                       if (absd(x, e->x) >= 11 || absd(y, e->y) >= 11) continue;\n\
                       if (e->type == 1) shoo(e); else if (!inv) die();\n\
                   }\n\
               }\n\
               int main(void) { for (u8 k = 0; k < 8; k++) { ents[k].type = k & 1 ? 1 : 2; ents[k].x = 45 + k * 3; ents[k].y = 58 + k; }\n\
                   ents[3].type = 0; collide(); inv = 1; collide(); return hits * 100 + ents[1].st * 10 + ents[5].st; }\n";
    let b = check("cc.c", src);
    // (the loop's shape also needs `--next`'s `range8` and `phi8`, which
    // no extra switch turns on: with `ZXC_NEXT=0` only the result is
    // checked)
    if std::env::var("ZXC_NEXT").as_deref() == Ok("0") {
        return;
    }
    let f = body(&b.asm, "_collide");
    let text = f.join("\n");
    assert!(!f.iter().any(|l| l == "dec a" || l == "dec (hl)"), "the counter in the frame:\n{text}");
    assert!(f.iter().any(|l| ["djnz", "dec b", "dec c", "dec d", "dec e", "dec h", "dec l"].iter().any(|p| l.starts_with(p))), "{text}");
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

/// A program of counted loops: rare calls in their bodies (behind random
/// tests), invariants used on every trip, enough live bytes to leave the
/// counter without a register, word fields stored through chained
/// offsets, `continue`, `break` and a switch (jumps to jumps), and a
/// recursive function with a counted loop (an IX frame).
fn program(r: &mut Rng) -> String {
    let ops = ["+", "-", "&", "|", "^"];
    let mut s = String::from(
        "typedef unsigned char u8; typedef unsigned int u16;\nu8 buf[96];\nstruct e { u8 t, s, x, y; u16 w, v; u8 z; } ents[8];\nu8 g1, g2 = 3, calls;\n\
         __attribute__((noinline)) void bump(u8 k) { calls += k; g1 ^= k; }\n\
         __attribute__((noinline)) u8 pick(u8 a, u8 b) { calls++; return (u8)(a * 3 + b); }\n",
    );
    let nf = 2 + r.below(3) as usize;
    for k in 0..nf {
        let o = |r: &mut Rng| ops[r.below(5) as usize];
        let trips = 1 + r.below(20);
        let (c0, c1) = (r.below(256), r.below(256));
        s += &format!("__attribute__((noinline)) u8 f{k}(u8 *d, u8 a, u8 b) {{\n    u8 acc = {}, m = {}, q = {};\n", r.below(256), r.below(256), r.below(256));
        let up = r.below(2) == 0;
        if up {
            s += &format!("    for (u8 n = 0; n < {trips}; n++) {{\n");
        } else {
            s += &format!("    for (u8 n = {}; n != {}; n++) {{\n", c0, (c0 + trips) & 255);
        }
        for _ in 0..1 + r.below(5) {
            s += &match r.below(10) {
                0 => format!("        if ((u8)(*d {} a) == {}) bump(acc);\n", o(r), r.below(8)),
                1 => format!("        if (acc > {c1}) {{ acc = pick(acc, b); continue; }}\n"),
                2 => format!("        acc = (u8)((acc {} a) {} *d);\n", o(r), o(r)),
                3 => format!("        m = (u8)(m {} (u8)(b {} *d)); q ^= m;\n", o(r), o(r)),
                4 => format!("        if ((u8)(acc ^ q) == {}) break;\n", r.below(256)),
                5 => format!("        switch ((u8)(*d & 3)) {{ case 0: acc += a; break; case 1: q -= b; break; case 2: if (acc & 1) bump(2); break; default: m ^= acc; }}\n"),
                6 => format!("        if (*d & {}) {{ if (acc & 2) acc ^= m; else q += {}; }}\n", 1 + r.below(255), r.below(9)),
                7 => format!("        d[1] = (u8)(acc {} q);\n", o(r)),
                8 => format!("        if (!(acc & {})) {{ bump(m); bump(q); }}\n", 1 + r.below(255)),
                _ => format!("        acc = (u8)(acc + (u8)(m {} q) + a);\n", o(r)),
            };
        }
        s += "        d++;\n    }\n    return (u8)(acc + m + q);\n}\n";
    }
    // a table walked through IY with rare calls (`cold-calls`): the
    // counter and the invariants `x`, `y` live across the calls
    let o = |r: &mut Rng| ops[r.below(5) as usize];
    s += &format!(
        "__attribute__((noinline)) u8 scan(u8 x, u8 y) {{\n    struct e *p = ents;\n    u8 hit = {};\n    for (u8 n = 0; n < 8; n++, p++) {{\n        if (!p->t || p->s >= {}) continue;\n        if ((u8)(p->x {} x) >= {}) continue;\n",
        r.below(9),
        1 + r.below(255),
        o(r),
        r.below(256)
    );
    for _ in 0..1 + r.below(3) {
        s += &match r.below(5) {
            0 => format!("        if (p->t == {}) bump(n); else hit += y;\n", r.below(4)),
            1 => format!("        p->s = pick(p->x, (u8)(y {} n));\n", o(r)),
            2 => format!("        if ((u8)(p->y {} y) < {}) {{ bump(x); hit++; }}\n", o(r), r.below(256)),
            3 => "        hit = (u8)(hit + x);\n".to_string(),
            _ => format!("        if (hit & {}) break;\n", 1 + r.below(255)),
        };
    }
    s += "    }\n    return (u8)(hit + x + y);\n}\n";
    // word fields stored through chained offsets
    s += &format!(
        "__attribute__((noinline)) void put(struct e *p, u8 k) {{\n    if (k & 1) {{ p->w = p->x + {}; p->v = {}; }}\n    else {{ p->w = (u16)pick(p->x, k) * {}; p->v = p->w + {}; p->z = k; }}\n}}\n",
        r.below(300),
        r.below(60000),
        1 + r.below(9),
        r.below(700)
    );
    // a recursive function with a counted loop (IX frame), with and
    // without registers to spare for its counter
    let pressure = r.below(2) == 0;
    s += &format!(
        "u16 rec(u8 n, u8 *p, u8 *q) {{\n    u16 t = 0; u8 a = {}, b = {};\n    if (n == 0) return {};\n    for (u8 i = 0; i < {}; i++) {{ t += (u8)(*p {} a){}; a += *p; b ^= (u8)(a + {}); if (b == {}) bump(b); p++;{} }}\n    return t + rec(n - 1, p, q) + a + b;\n}}\n",
        r.below(256),
        r.below(256),
        r.below(99),
        1 + r.below(9),
        ops[r.below(5) as usize],
        if pressure { " + (u8)(*q + b)" } else { "" },
        if pressure { "*q" } else { "i" },
        r.below(256),
        if pressure { " q += 2;" } else { "" }
    );
    s += "int main(void) {\n    u16 t = 0;\n    for (u8 k = 0; k < 96; k++) buf[k] = (u8)(k * 37 + 11);\n";
    s += "    for (u8 k = 0; k < 8; k++) { ents[k].t = k & 3; ents[k].x = k * 29 + 1; }\n";
    for k in 0..nf {
        s += &format!("    t += f{k}(buf + {}, {}, {});\n", r.below(60), r.below(256), r.below(256));
    }
    for k in 0..1 + r.below(3) {
        s += &format!("    put(&ents[{}], {});\n", r.below(8), r.below(256) + k);
    }
    s += &format!("    t += scan({}, {});\n", r.below(256), r.below(256));
    s += &format!("    t += rec({}, buf + {}, buf + {});\n", 1 + r.below(3), r.below(40), r.below(40));
    s += "    for (u8 k = 0; k < 96; k++) t += buf[k] * (u16)(k + 1);\n    for (u8 k = 0; k < 8; k++) t += ents[k].w ^ ents[k].v ^ ents[k].z;\n    return t + calls + g1;\n}\n";
    s
}

#[test]
fn generated_programs_match_the_interpreter() {
    on();
    let seeds: u64 = std::env::var("ZXC_RA2_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    let (mut memc, mut ixc, mut walked, mut iyc) = (0u64, 0u64, 0u64, 0u64);
    for seed in 0..seeds {
        let mut r = Rng(seed * 7919 + 31);
        let src = program(&mut r);
        let b = check(&format!("ra2_{seed}.c"), &src);
        let lines: Vec<String> = b.asm.lines().map(|l| l.trim().to_ascii_lowercase()).collect();
        memc += lines.iter().any(|l| l.starts_with("dec (hl)")) as u64;
        ixc += lines.iter().any(|l| l.starts_with("dec (ix")) as u64;
        walked += lines.iter().any(|l| l.starts_with("djnz") || l.starts_with("dec b")) as u64;
        iyc += body(&b.asm, "_scan").iter().any(|l| l.contains("(iy+")) as u64;
    }
    assert!(seeds < 50 || walked * 2 >= seeds, "DJNZ counters in only {walked} of {seeds} programs");
    assert!(seeds < 50 || memc * 20 >= seeds, "`dec (hl)` counters in only {memc} of {seeds} programs");
    assert!(seeds < 50 || ixc * 4 >= seeds, "`dec (ix+d)` counters in only {ixc} of {seeds} programs");
    assert!(seeds < 50 || iyc * 2 >= seeds, "the table walk through IY in only {iyc} of {seeds} programs");
    eprintln!("ra2 generated: {seeds} programs; dec (hl) in {memc}, dec (ix+d) in {ixc}, counters in B in {walked}, IY table walks in {iyc}");
}
