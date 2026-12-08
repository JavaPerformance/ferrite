//! Parallel copies and big IX frames (M7.1).
//!
//! Saltglass's "internal: parallel copy deadlock" (PROGRESS.md M7.1) was
//! not a cycle: `frame` (named by assembler and calling the Kit, so
//! counted as recursive) had an IX frame of 147 bytes once its callees
//! were inlined, and every home past 128 bytes was clamped to (ix-128),
//! so two live values shared a byte and no order of the block-end moves
//! could place both. IX now points below the frame's top when the frame
//! is bigger than 128 bytes (`rebias_ix` in zxc-z80 isel.rs).
//!
//! Checked here: big IX frames against the IR interpreter (both
//! profiles), unwinding and variables in them, the error past what
//! (ix+d) reaches, Saltglass with its callees called directly, and
//! generated programs whose loops permute many variables of mixed widths
//! (cycles in the block-end copies) around calls with four register
//! arguments, against the interpreter.

mod common;

use common::*;
use zxc::run::Session;
use zxc::{Options, Profile, SourceFile};
use zxc_debug::Addr;

fn both(name: &str, src: &str) -> Vec<(Profile, Result<zxc::Build, Vec<String>>)> {
    [Profile::Debug, Profile::Release].into_iter().map(|p| (p, build(name, src, p))).collect()
}

fn ix_frame_size(b: &zxc::Build, f: &str) -> u16 {
    match b.debug.function(f).unwrap_or_else(|| panic!("no function {f}")).frame {
        zxc_debug::FrameKind::Ix { size } => size,
        ref k => panic!("{f}: not an IX frame: {k:?}"),
    }
}

/// A recursive function (an IX frame) with 96 bytes of array, a long
/// and eight words live across the recursive call.
const BIG: &str = "typedef unsigned char u8; typedef unsigned int u16; typedef unsigned long u32;
u16 deep(u8 n, u16 seed)
{
    u8 buf[96];
    u16 a = seed + 1, b = seed * 3, c = seed ^ 0x55AA, d = seed + n;
    u16 e = a + b, f = c - d, g = e ^ f, h = g + n;
    u32 big = (u32)seed * 40503u;
    for (u8 i = 0; i < 96; i++)
        buf[i] = (u8)(seed + i * n);
    u16 r = 0;
    if (n > 0)
        r = deep(n - 1, seed * 7 + 3);
    u16 s = 0;
    for (u8 i = 0; i < 96; i += 3)
        s += buf[i];
    return r + s + a + b + c + d + e + f + g + h + (u16)(big >> 9);
}
int main(void) { return deep(5, 11); }
";

#[test]
fn big_ix_frames_match_the_interpreter() {
    for (p, b) in both("big.c", BIG) {
        let b = b.unwrap_or_else(|e| panic!("{p:?}: {}", e.join("\n")));
        let size = ix_frame_size(&b, "deep");
        assert!(size > 128, "{p:?}: the frame is {size} bytes (the test wants more than 128)");
        assert_eq!(run_machine(&b, 50_000_000), run_interp(&b), "{p:?}");
    }
}

/// The debugger in a biased frame: unwinding through six of them, and a
/// variable read in each (CFA and locations moved with IX).
#[test]
fn big_ix_frames_unwind_and_show_variables() {
    let b = build("big.c", BIG, Profile::Debug).unwrap();
    assert!(ix_frame_size(&b, "deep") > 128);
    let d = &b.debug;
    // The line `return r + s + ...` in the innermost call (n = 0).
    let bps: Vec<u16> = d.breakpoints("big.c", 16).iter().map(|a| a.addr).collect();
    assert!(!bps.is_empty());
    let mut s = Session::new(&b, None, false);
    loop {
        assert!(!s.done() && s.steps < 10_000_000, "no stop");
        s.step();
        if bps.contains(&s.pc()) {
            break;
        }
    }
    let mem = |a: u16| s.machine.peek(a);
    let frames = d.unwind(&s.regs(), &mem);
    let names: Vec<&str> = frames.iter().filter_map(|f| f.function.as_deref()).collect();
    assert_eq!(names, ["deep"; 6].into_iter().chain(["main"]).collect::<Vec<_>>());
    assert!(frames.iter().all(|f| f.exact));
    // Each frame's n (0..5) and seed (11, 80, 563, ...).
    let mut seeds = vec![11u16];
    for _ in 0..5 {
        let x = *seeds.last().unwrap();
        seeds.push(x.wrapping_mul(7).wrapping_add(3));
    }
    for (k, fr) in frames[..6].iter().enumerate() {
        let mut regs = s.regs();
        regs.pc = fr.pc;
        regs.sp = fr.sp;
        regs.ix = fr.ix;
        let read = |name: &str| {
            let v = d.variable_at(name, Addr::flat(fr.pc)).unwrap_or_else(|| panic!("no {name}"));
            let bytes = if k == 0 { d.read_variable(v, &regs, &mem) } else { d.read_outer_variable(v, &regs, &mem) };
            bytes.map(|b| u16::from_le_bytes([b[0], *b.get(1).unwrap_or(&0)]))
        };
        assert_eq!(read("n"), Some(k as u16), "frame {k}");
        assert_eq!(read("seed"), Some(seeds[5 - k]), "frame {k}");
        assert_eq!(read("a"), Some(seeds[5 - k].wrapping_add(1)), "frame {k}");
        assert_eq!(read("h"), Some(
            {
                let x = seeds[5 - k];
                let (a, b, c, d) = (x.wrapping_add(1), x.wrapping_mul(3), x ^ 0x55AA, x.wrapping_add(k as u16));
                let (e, f) = (a.wrapping_add(b), c.wrapping_sub(d));
                (e ^ f).wrapping_add(k as u16)
            }
        ), "frame {k}");
    }
}

/// A frame of over 160 bytes with arrays (reached through SP) builds; variables
/// reached by (ix+d) spanning more than 256 bytes are a clear error.
#[test]
fn an_ix_frame_past_what_ix_reaches_is_a_clear_error() {
    let src = BIG.replace("u8 buf[96];", "u8 buf[96]; u8 more[40]; more[n] = 1; buf[0] = more[seed & 1];");
    for (p, b) in both("big.c", &src) {
        let b = b.unwrap_or_else(|e| panic!("{p:?}: {}", e.join("\n")));
        assert!(ix_frame_size(&b, "deep") > 160, "{p:?}: {}", ix_frame_size(&b, "deep"));
        assert_eq!(run_machine(&b, 50_000_000), run_interp(&b), "{p:?}");
    }
    let mut src = String::from("unsigned long deep(unsigned char n)\n{\n");
    for i in 0..70 {
        src += &format!("    unsigned long v{i} = n * {}ul;\n", i + 1);
    }
    src += "    unsigned long r = n ? deep(n - 1) : 0;\n    return r";
    for i in 0..70 {
        src += &format!(" + v{i}");
    }
    src += ";\n}\nint main(void) { return (int)deep(3); }\n";
    let e = build("vars.c", &src, Profile::Debug).err().expect("built");
    let all = e.join("\n");
    assert!(all.contains("too big for an IX frame"), "{all}");
    assert!(!all.contains("deadlock"), "{all}");
}

/// Saltglass with its movers, view and HUD called directly from
/// `update` (games/saltglass calls them through `static void (*const
/// f)(...)` pointers because of the "deadlock"): it builds. (The game's
/// own tests, with SALTGLASS_DIR naming such a copy, pass on it:
/// goldens, the replay, the robot playtester.)
#[test]
fn saltglass_with_direct_calls_builds() {
    let games = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
    let dir = games.join("saltglass");
    let Ok(main) = std::fs::read_to_string(dir.join("main.c")) else {
        eprintln!("(no games/saltglass: skipped)");
        return;
    };
    let pairs = [
        ("tank_fn", "move_tank"),
        ("shot_fn", "move_shot"),
        ("bombs_fn", "move_bombs"),
        ("enemies_fn", "move_enemies"),
        ("chips_fn", "move_chips"),
        ("hud_fn", "draw_hud"),
        ("view_fn", "draw_view"),
        ("hint_fn", "nearest_hint"),
    ];
    let mut text: String = main.lines().filter(|l| !(l.starts_with("static") && l.contains("(*const"))).map(|l| format!("{l}\n")).collect();
    for (p, f) in pairs {
        text = text.replace(&format!("{p}("), &format!("{f}("));
    }
    assert!(!text.contains("_fn("), "the pointers are still called");
    let read = |p: &str| -> std::io::Result<Vec<u8>> {
        if zx_pack::include::normalise(p) == "main.c" { Ok(text.clone().into_bytes()) } else { std::fs::read(dir.join(p)) }
    };
    let m = zx_pack::include::read_manifest(&read).unwrap_or_else(|e| panic!("{}", e.message));
    // (`call-save` off: with it `frame` keeps more values in registers
    // across its calls and its frame is 124 bytes, under the 128 this
    // test is about.)
    let b = zxc::project::build_project_adjusted(&m, &read, &zxc::project::lister(&dir), &|o| o.opt = o.opt.clone().without("call-save")).unwrap_or_else(|e| {
        panic!("{}\n{}", e.message, e.errors.iter().map(|x| format!("{}:{}: {}", x.file, x.line, x.message)).collect::<Vec<_>>().join("\n"))
    });
    // `frame` (update inlined) has the big IX frame.
    let f = b.build.debug.function("frame").expect("frame");
    match f.frame {
        zxc_debug::FrameKind::Ix { size } => assert!(size > 128, "frame is {size} bytes"),
        ref k => panic!("frame: {k:?}"),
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

const TYPES: [&str; 5] = ["u8", "u16", "u32", "i8", "i16"];

/// A program whose loop permutes its variables (every assignment of a
/// group reads the old values: the block parameters' copies form
/// cycles), calls a function with four register arguments with the
/// counter live across it, and (`rec`) recurses with everything live
/// across the call (an IX frame; `pad` bytes of array make it big).
fn generate(seed: u64, rec: bool) -> String {
    let mut g = Rng(seed * 7919 + 17);
    let nv = 3 + g.below(10) as usize;
    let ty: Vec<usize> = (0..nv).map(|_| g.below(5) as usize).collect();
    let mut s = String::from(
        "typedef unsigned char u8; typedef unsigned int u16; typedef unsigned long u32; typedef signed char i8; typedef int i16;\n\
         volatile u8 vin = 4;\n\
         u16 sink(u8 a, u8 b, u8 c, u8 d) { return (u16)a * 3 + (u16)b * 5 + c * 7 + d; }\n",
    );
    let pad = if rec { [0, 0, 16, 40, 64, 80][g.below(6) as usize] } else { 0 };
    s += if rec { "u16 f(u8 n, u16 seed)\n{\n" } else { "u16 f(u8 n, u16 seed)\n{\n" };
    if pad > 0 {
        s += &format!("    u8 pad[{pad}];\n    for (u8 j = 0; j < {pad}; j++) pad[j] = (u8)(seed + j);\n");
    }
    for (i, &t) in ty.iter().enumerate() {
        s += &format!("    {} v{i} = ({})(seed * {} + {});\n", TYPES[t], TYPES[t], 3 + g.below(200), g.below(1000));
    }
    s += "    u16 acc = 0;\n    for (u8 i = 0; i < n; i++) {\n";
    let groups = 1 + g.below(3);
    for k in 0..groups {
        // A random permutation of a random subset (often a rotation).
        let m = 2 + g.below(nv as u32 - 1) as usize;
        let mut idx: Vec<usize> = (0..nv).collect();
        for i in (1..nv).rev() {
            idx.swap(i, g.below(i as u32 + 1) as usize);
        }
        let sub = &idx[..m];
        let mut perm: Vec<usize> = sub.to_vec();
        if g.below(2) == 0 {
            perm.rotate_left(1);
        } else {
            for i in (1..m).rev() {
                perm.swap(i, g.below(i as u32 + 1) as usize);
            }
        }
        let cond = match g.below(3) {
            0 => String::new(),
            1 => format!("if (i & {}) ", 1 + g.below(3)),
            _ => format!("if (v{} > v{}) ", sub[0], sub[m - 1]),
        };
        s += &format!("        {cond}{{\n");
        for (j, (&d, &src)) in sub.iter().zip(&perm).enumerate() {
            let e = match g.below(4) {
                0 => format!("v{src} + {}", g.below(9)),
                1 => format!("v{src} ^ i"),
                _ => format!("v{src}"),
            };
            s += &format!("            {} t{k}_{j} = ({})({e});\n", TYPES[ty[d]], TYPES[ty[d]]);
        }
        for (j, &d) in sub.iter().enumerate() {
            s += &format!("            v{d} = t{k}_{j};\n");
        }
        s += "        }\n";
    }
    let a = g.below(nv as u32) as usize;
    let b = g.below(nv as u32) as usize;
    s += &format!("        acc += sink((u8)v{a}, i < (u8)v{b} ? 128 : 32, 7 + i, (u8)(v{} + i));\n", g.below(nv as u32));
    s += "    }\n";
    if rec {
        s += "    if (n > 0)\n        acc += f(n - 1, seed * 5 + 1);\n";
    }
    if pad > 0 {
        s += &format!("    acc += pad[seed % {pad}];\n");
    }
    s += "    return acc";
    for i in 0..nv {
        s += &format!(" ^ (u16)v{i}");
    }
    s += ";\n}\nint main(void) { return f(vin, 99); }\n";
    s
}

/// Found by the generator (seed 292, release): a cycle between B and a
/// block parameter's home; the value saved from that home to a
/// temporary was read back from the home after the other value had been
/// written there (the old value still counted as in its home).
#[test]
fn cycle_through_a_parameter_home() {
    let src = generate(292, false);
    let b = build("gen.c", &src, Profile::Release).unwrap();
    assert_eq!(run_machine(&b, 10_000_000), Ok(4266));
    assert_eq!(run_interp(&b), Ok(4266));
}

#[test]
fn generated_parallel_copies_match_the_interpreter() {
    let n: u64 = std::env::var("ZXC_PCOPY_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    let (mut ran, mut big, mut too_big) = (0, 0, 0);
    let mut bad = Vec::new();
    for seed in 0..n {
        let rec = seed % 2 == 1;
        let src = generate(seed, rec);
        for p in [Profile::Debug, Profile::Release] {
            let o = Options { profile: p, ..Default::default() };
            let b = match zxc::build_c(&[SourceFile::new("gen.c", &src)], &[], &|_, _| None, &o) {
                Ok(b) => b,
                Err(e) if e.iter().all(|e| e.contains("too big for an IX frame")) => {
                    too_big += 1;
                    continue;
                }
                Err(e) => {
                    bad.push(format!("seed {seed} {p:?}: {}\n{src}", e.join("\n")));
                    continue;
                }
            };
            if rec && ix_frame_size(&b, "f") > 128 {
                big += 1;
            }
            let (m, i) = (run_machine(&b, 100_000_000), run_interp(&b));
            if m != i {
                bad.push(format!("seed {seed} {p:?}: machine {m:?}, interpreter {i:?}\n{src}"));
            }
            ran += 1;
        }
    }
    assert!(bad.is_empty(), "{} of {ran} differ or fail:\n{}", bad.len(), bad[0]);
    eprintln!("{ran} builds, {big} with IX frames over 128 bytes ({too_big} past what IX reaches, refused)");
    assert!(big > 0, "no generated frame was big");
    assert!(too_big * 10 <= ran, "{too_big} refused");
}
