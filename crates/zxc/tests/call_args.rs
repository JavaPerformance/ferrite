//! Call arguments built from nested indexing (M8.1).
//!
//! Glimmerwood 2's `kit_bg_set_attr(pal_table[glyph_class[map[i]] + lv],
//! col, row)` (A = colour, B = col, C = row) stopped the release build
//! with "internal error: register a is in use". The colour, loaded last
//! by the call's ordering, was already in A (in place: placed first and
//! locked); `col` then went to B by loading the pair BC from its home
//! (C not yet placed), and `row` to C had to go through A (B locked), so
//! zxc-z80's `load_byte` clobbered the locked A. It now goes through HL,
//! or keeps A on the stack.
//!
//! Checked here: that call (and the shorter forms that failed the same
//! way) against the IR interpreter, and generated programs whose calls of
//! asm routines with random register contracts (bytes and pairs, extra
//! clobbers) and of compiled functions take arguments of nested table
//! indexing, against the interpreter, in both profiles, with and without
//! `--next`.

mod common;

use common::*;
use zxc::{Options, Profile, SourceFile};

/// Byte offsets of the registers in `m81buf` after the routine's
/// `ld (m81buf),a / ld (m81buf+1),bc / ld (m81buf+3),de / ld (m81buf+5),hl`.
fn reg_off(r: &str) -> u16 {
    match r {
        "A" => 0,
        "C" => 1,
        "B" => 2,
        "E" => 3,
        "D" => 4,
        "L" => 5,
        "H" => 6,
        _ => panic!("{r}"),
    }
}

/// An asm routine taking `inputs` (register, width) and returning in HL a
/// hash of the input bytes in order; it also changes `extra` pairs (and
/// declares them clobbered).
struct Routine {
    name: String,
    inputs: Vec<(&'static str, u8)>,
    extra: Vec<&'static str>,
}

impl Routine {
    fn bytes(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        for (r, w) in &self.inputs {
            if *w == 1 {
                v.push(*r);
            } else {
                let (h, l) = match *r {
                    "BC" => ("B", "C"),
                    "DE" => ("D", "E"),
                    _ => ("H", "L"),
                };
                v.push(l);
                v.push(h);
            }
        }
        v
    }

    fn decl(&self) -> String {
        let ps: Vec<String> = (0..self.inputs.len()).map(|i| format!("{} p{i}", if self.inputs[i].1 == 1 { "u8" } else { "u16" })).collect();
        let cs: Vec<String> =
            self.inputs.iter().enumerate().map(|(i, (r, w))| format!("{r}=p{i}:{}", if *w == 1 { "u8" } else { "u16" })).collect();
        let mut clob = String::from("AF HL");
        for x in &self.extra {
            clob += " ";
            clob += x;
        }
        format!("u16 {}({}) __contract(\"{}({}) -> HL=r:u16 clobbers {clob}\");\n", self.name, ps.join(", "), self.name, cs.join(", "))
    }

    fn asm(&self) -> String {
        let mut s = format!("{}:\n  ld (m81buf),a\n  ld (m81buf+1),bc\n  ld (m81buf+3),de\n  ld (m81buf+5),hl\n  ld hl,0\n", self.name);
        for (j, r) in self.bytes().iter().enumerate() {
            s += &format!("  ld a,(m81buf+{})\n  add hl,hl\n  xor l\n  ld l,a\n  ld a,h\n  add a,{}\n  ld h,a\n", reg_off(r), j + 1);
        }
        for x in &self.extra {
            s += &format!("  ld {},$5AA5\n", x.to_lowercase());
        }
        s + "  ret\n"
    }

    /// What the routine returns, for the interpreter.
    fn eval(&self, args: &[u64]) -> u64 {
        let mut bytes = Vec::new();
        for ((_, w), a) in self.inputs.iter().zip(args) {
            bytes.push(*a as u8);
            if *w == 2 {
                bytes.push((*a >> 8) as u8);
            }
        }
        let mut hl: u16 = 0;
        for (j, b) in bytes.iter().enumerate() {
            hl = hl.wrapping_add(hl);
            hl = (hl & 0xFF00) | ((hl as u8) ^ b) as u16;
            hl = hl.wrapping_add(((j as u16) + 1) << 8);
        }
        hl as u64
    }
}

/// Build for the machine with `routines` in asm, and run main both on
/// the machine and in the interpreter (the routines evaluated there).
fn check(name: &str, c: &str, routines: &[Routine], o: &Options) -> Result<(), String> {
    let mut asm = String::from("m81buf: defs 7\n");
    for r in routines {
        asm += &r.asm();
    }
    let b = zxc::build_c(&[SourceFile::new(name, c)], &[SourceFile::new("r.asm", &asm)], &|_, _| None, o).map_err(|e| e.join("\n"))?;
    let m = run_machine(&b, 200_000_000)?;
    let mut it = zxc_ir::interp::Interp::new(&b.module)?;
    it.externs = Some(Box::new(|n: &str, args: &[u64], _mem: &mut [u8]| {
        let r = routines.iter().find(|r| r.name == n || n.strip_prefix("kit_") == Some(&r.name)).ok_or_else(|| format!("no routine {n}"))?;
        Ok(Some(r.eval(args)))
    }));
    let i = it.call("main", &[])?.unwrap_or(0) as u16;
    if m != i {
        return Err(format!("machine {m}, interpreter {i}"));
    }
    Ok(())
}

fn options() -> Vec<(String, Options)> {
    let mut v = Vec::new();
    for p in [Profile::Debug, Profile::Release] {
        for next in [false, true] {
            if p == Profile::Debug && next {
                continue;
            }
            v.push((format!("{p:?}{}", if next { " --next" } else { "" }), Options { profile: p, next, ..Default::default() }));
        }
    }
    v
}

const TYPES: &str = "typedef unsigned char u8; typedef unsigned int u16;\n";

/// Glimmerwood 2's line, and the shorter forms that failed the same way.
#[test]
fn glimmerwood2_set_attr_call_builds_and_matches() {
    let set_attr = || Routine { name: "bg_set_attr".into(), inputs: vec![("A", 1), ("B", 1), ("C", 1)], extra: vec![] };
    let tables = "u8 pal_table[36]; u8 glyph_class[256]; u8 bgmap[24][32];\nu16 acc;\n";
    let fill = "    for (u16 k = 0; k < 768; k++) (&bgmap[0][0])[k] = (u8)(k * 7 + 3);\n\
                \x20   for (u16 k = 0; k < 256; k++) glyph_class[k] = (u8)(k % 30);\n\
                \x20   for (u8 k = 0; k < 36; k++) pal_table[k] = (u8)(k * 11 + 1);\n";
    let bodies = [
        "u8 *map = &bgmap[0][0];\n    acc += kit_bg_set_attr(pal_table[glyph_class[map[i]] + lv], col, row);",
        "acc += kit_bg_set_attr(pal_table[glyph_class[(&bgmap[0][0])[i]] + lv], col, row);",
        "acc += kit_bg_set_attr(pal_table[glyph_class[i & 255] + lv], col, row);",
        "acc += kit_bg_set_attr(pal_table[(i & 31) + lv], col, row);",
        "acc += kit_bg_set_attr(pal_table[lv], col, row);",
    ];
    for (k, body) in bodies.iter().enumerate() {
        let src = format!(
            "{TYPES}{tables}{}static void cell_relight_e(u8 col, u8 row, u16 i, u8 lv)\n{{\n    {body}\n}}\n\
             volatile u8 vin = 2;\n\
             int main(void)\n{{\n{fill}    for (u8 r = 0; r < 24; r += 5)\n        for (u8 c = 0; c < 32; c += 3)\n            cell_relight_e(c, r, ((u16)r << 5) + c, vin + (c & 3));\n    return acc;\n}}\n",
            set_attr().decl().replace("u16 bg_set_attr", "u16 kit_bg_set_attr"),
        );
        for (what, o) in options() {
            check("g2.c", &src, &[set_attr()], &o).unwrap_or_else(|e| panic!("form {k}, {what}: {e}\n{src}"));
        }
    }
}

/// The game's own shape: a `void` routine (A, B, C; clobbers AF HL) and
/// the tables from asm.
#[test]
fn glimmerwood2_cell_relight_e_compiles() {
    let src = format!(
        "{TYPES}extern const u8 pal_table[36];\nextern const u8 glyph_class[256];\nextern u8 kit_bg_map[24][32] __at(0xB700);\n\
         void kit_bg_set_attr(u8 colour, u8 col, u8 row)\n    __contract(\"bg_set_attr(A=colour:u8, B=col:u8, C=row:u8) clobbers AF HL cost 131..276 stack 4\");\n\
         static void cell_relight_e(u8 col, u8 row, u16 i, u8 lv)\n{{\n    u8 *map = &kit_bg_map[0][0];\n    kit_bg_set_attr(pal_table[glyph_class[map[i]] + lv], col, row);\n}}\n\
         volatile u8 vin;\nint main(void) {{ cell_relight_e(vin, vin + 1, vin * 3, vin); cell_relight_e(3, 4, 99, 2); return 0; }}\n"
    );
    let asm = "_pal_table: defs 36\n_glyph_class: defs 256\nbg_set_attr: ret\n";
    for (what, o) in options() {
        zxc::build_c(&[SourceFile::new("g2.c", &src)], &[SourceFile::new("t.asm", asm)], &|_, _| None, &o)
            .unwrap_or_else(|e| panic!("{what}: {}", e.join("\n")));
    }
}

// ------------------------------------------------------------ generated

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

/// A random register contract: 1-4 inputs, bytes or pairs, no register
/// twice.
fn routine(g: &mut Rng, name: String) -> Routine {
    let n = 1 + g.below(4) as usize;
    let mut used: Vec<&str> = Vec::new();
    let mut inputs = Vec::new();
    for _ in 0..n * 3 {
        if inputs.len() == n {
            break;
        }
        let (r, w): (&'static str, u8) = match g.below(10) {
            0 => ("A", 1),
            1 => ("B", 1),
            2 => ("C", 1),
            3 => ("D", 1),
            4 => ("E", 1),
            5 => ("H", 1),
            6 => ("L", 1),
            7 => ("BC", 2),
            8 => ("DE", 2),
            _ => ("HL", 2),
        };
        let halves: Vec<&str> = if w == 1 { vec![r] } else { vec![&r[..1], &r[1..]] };
        if halves.iter().any(|h| used.contains(h)) {
            continue;
        }
        used.extend(halves);
        inputs.push((r, w));
    }
    let mut extra = Vec::new();
    for p in ["BC", "DE"] {
        if g.below(3) == 0 {
            extra.push(p);
        }
    }
    Routine { name, inputs, extra }
}

/// A byte expression of nested indexing over the tables (`t0`-`t2`
/// 512 bytes, `map` 768, `w0` 256 words), the parameters and locals.
fn byte_expr(g: &mut Rng, vars8: &[String], vars16: &[String], depth: u32) -> String {
    let leaf = |g: &mut Rng| -> String {
        match g.below(3) {
            0 => format!("{}", g.below(256)),
            _ => vars8[g.below(vars8.len() as u32) as usize].clone(),
        }
    };
    if depth == 0 {
        return leaf(g);
    }
    let t = g.below(3);
    match g.below(9) {
        0 => leaf(g),
        1 | 2 => format!("t{t}[{}]", byte_expr(g, vars8, vars16, depth - 1)),
        3 => format!("t{t}[{} + {}]", byte_expr(g, vars8, vars16, depth - 1), byte_expr(g, vars8, vars16, depth - 1)),
        4 => format!("pm[{} & 511]", vars16[g.below(vars16.len() as u32) as usize]),
        5 => format!("(&map[0][0])[{} & 511]", vars16[g.below(vars16.len() as u32) as usize]),
        6 => format!("pt[{}]", byte_expr(g, vars8, vars16, depth - 1)),
        7 => format!("(u8)w0[{}]", byte_expr(g, vars8, vars16, depth - 1)),
        _ => format!("(u8)({} + {})", byte_expr(g, vars8, vars16, depth - 1), leaf(g)),
    }
}

fn word_expr(g: &mut Rng, vars8: &[String], vars16: &[String], depth: u32) -> String {
    match g.below(5) {
        0 => vars16[g.below(vars16.len() as u32) as usize].clone(),
        1 => format!("w0[{}]", byte_expr(g, vars8, vars16, depth)),
        2 => format!("(u16)({} + {})", vars16[g.below(vars16.len() as u32) as usize], byte_expr(g, vars8, vars16, depth)),
        3 => format!("({} << 3) + {}", byte_expr(g, vars8, vars16, depth), g.below(300)),
        _ => byte_expr(g, vars8, vars16, depth),
    }
}

/// A program: tables, `nr` asm routines and two compiled callees, and a
/// function with byte and word parameters whose loop calls them with
/// nested-index arguments (some values live across the calls).
fn generate(seed: u64) -> (String, Vec<Routine>) {
    let mut g = Rng(seed * 104729 + 7);
    let nr = 1 + g.below(3) as usize;
    let routines: Vec<Routine> = (0..nr).map(|k| routine(&mut g, format!("mix{k}"))).collect();
    let mut s = String::from(TYPES);
    s += "u8 t0[512], t1[512], t2[512]; u8 map[24][32]; u16 w0[256];\nvolatile u8 vin = 3;\n";
    for r in &routines {
        s += &r.decl();
    }
    s += "__attribute__((noinline)) u16 cf0(u8 a, u16 b, u8 c) { return (u16)a * 31 + (b ^ 0x1234) + c * 7; }\n";
    s += "__attribute__((noinline)) u16 cf1(u16 a, u8 b) { return (a << 1) - b; }\n";
    // The function under test: 2-3 parameters (the register slots).
    let np = 2 + g.below(2) as usize;
    let mut params = Vec::new();
    let (mut v8, mut v16) = (Vec::new(), Vec::new());
    for i in 0..np {
        if g.below(3) == 0 {
            params.push(format!("u16 q{i}"));
            v16.push(format!("q{i}"));
        } else {
            params.push(format!("u8 p{i}"));
            v8.push(format!("p{i}"));
        }
    }
    if v8.is_empty() {
        params.push("u8 p9".into());
        v8.push("p9".into());
    }
    if v16.is_empty() {
        v16.push("(u16)(p0 * 3)".replace("p0", &v8[0]));
    }
    s += &format!("u16 f({})\n{{\n    u8 *pm = &map[0][0];\n    const u8 *pt = t1 + {};\n    u16 acc = 0;\n", params.join(", "), v8[0]);
    let nl = g.below(3);
    for k in 0..nl {
        let e = byte_expr(&mut g, &v8, &v16, 2);
        s += &format!("    u8 l{k} = {e};\n");
        v8.push(format!("l{k}"));
    }
    s += "    for (u8 i = 0; i < 6; i++) {\n";
    v8.push("i".into());
    let ncalls = 1 + g.below(3);
    for _ in 0..ncalls {
        let call = match g.below(5) {
            0 => format!("cf0({}, {}, {})", byte_expr(&mut g, &v8, &v16, 3), word_expr(&mut g, &v8, &v16, 2), byte_expr(&mut g, &v8, &v16, 3)),
            1 => format!("cf1({}, {})", word_expr(&mut g, &v8, &v16, 2), byte_expr(&mut g, &v8, &v16, 3)),
            _ => {
                let r = &routines[g.below(nr as u32) as usize];
                let args: Vec<String> = r
                    .inputs
                    .iter()
                    .map(|(_, w)| if *w == 1 { byte_expr(&mut g, &v8, &v16, 3) } else { word_expr(&mut g, &v8, &v16, 2) })
                    .collect();
                format!("{}({})", r.name, args.join(", "))
            }
        };
        s += &format!("        acc = (acc << 1) + {call};\n");
        if g.below(2) == 0 {
            let v = v8[g.below(v8.len() as u32) as usize].clone();
            if v.starts_with('l') {
                s += &format!("        {v} = (u8)({v} + acc);\n");
            }
        }
    }
    s += "    }\n    return acc";
    for v in &v8 {
        if v != "i" {
            s += &format!(" ^ {v}");
        }
    }
    s += ";\n}\n";
    // main: the tables, then f with constants and with the volatile.
    s += "int main(void)\n{\n";
    s += &format!(
        "    for (u16 k = 0; k < 512; k++) {{ t0[k] = (u8)(k * {} + 1); t1[k] = (u8)(k ^ {}); t2[k] = (u8)(k * k + {}); }}\n",
        3 + 2 * g.below(40),
        g.below(256),
        g.below(256)
    );
    s += &format!("    for (u16 k = 0; k < 768; k++) (&map[0][0])[k] = (u8)(k * {});\n", 5 + 2 * g.below(30));
    s += &format!("    for (u16 k = 0; k < 256; k++) w0[k] = k * {} + 77;\n", 1 + g.below(500));
    let args = |g: &mut Rng, vol: bool| -> String {
        params
            .iter()
            .map(|p| {
                let c = if p.starts_with("u16") { g.below(65536) } else { g.below(256) };
                if vol { format!("{c} + vin") } else { format!("{c}") }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (a1, a2) = (args(&mut g, false), args(&mut g, true));
    s += &format!("    return f({a1}) + f({a2});\n}}\n");
    (s, routines)
}

#[test]
fn generated_nested_index_call_arguments_match_the_interpreter() {
    let n: u64 = std::env::var("ZXC_CALLARGS_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    let mut bad = Vec::new();
    let mut ran = 0;
    for seed in 0..n {
        let (src, routines) = generate(seed);
        for (what, o) in options() {
            if let Err(e) = check("gen.c", &src, &routines, &o) {
                bad.push(format!("seed {seed} {what}: {e}\n{src}\n{}", routines.iter().map(|r| r.decl()).collect::<String>()));
            }
            ran += 1;
        }
    }
    assert!(bad.is_empty(), "{} of {ran} differ or fail:\n{}", bad.len(), bad[0]);
    eprintln!("{ran} builds matched the interpreter");
}
