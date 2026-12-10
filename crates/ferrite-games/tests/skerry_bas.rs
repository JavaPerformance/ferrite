//! Skerry Post in BASIC (games/skerry-bas) beside the C game
//! (games/skerry), on the emulated 128K: the generated sources on the
//! disk are current (the studio's Build & Run reads them); the BASIC
//! build; the replay parity test (FLIGHT.md §6: one recorded flight
//! replayed through C, BASIC and the Kit's own asm, the game's state
//! equal at every physics step); the update times of C and BASIC
//! compared; screenshots of the two side by side (FERRITE_SHOTS).

use ferrite_games::harness::{shots_dir, Game};
use ferrite_games::front_end::{until_scene, FE_ATTRACT, FE_TITLE};
use ferrite_games::skerry;
use zx::{Machine, Model, Options};

fn build(p: &ferrite_games::project::Project, what: &str) -> zx_pack::BuildOutput {
    let mut m = p.manifest().unwrap();
    if let Some(org) = std::env::var("SKERRY_ORG").ok().and_then(|v| u16::from_str_radix(&v, 16).ok()) {
        m.compile.org = Some(org);
    }
    let b = p.build(&m).unwrap_or_else(|e| panic!("{what}: {e}\n{e:?}"));
    eprintln!("{what}:\n{}\n{}", b.output.report, b.kit.as_ref().unwrap().report());
    if let Some(dir) = std::env::var_os("SKERRY_DUMP") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let k = b.kit.as_ref().unwrap();
        std::fs::write(dir.join(format!("{what}-kit.bas")), &k.basic).unwrap();
        std::fs::write(dir.join(format!("{what}.asm")), &b.build.asm).unwrap();
        let mut syms: Vec<_> = b.output.symbols.clone();
        syms.sort_by_key(|s| s.1);
        let text: String = syms.iter().map(|(n, a)| format!("{a:04X} {n}\n")).collect();
        std::fs::write(dir.join(format!("{what}-syms.txt")), text).unwrap();
    }
    b.output
}

fn build_c() -> zx_pack::BuildOutput {
    build(&skerry::project(), "c")
}

fn build_bas() -> zx_pack::BuildOutput {
    build(&skerry::project_bas(), "bas")
}

fn boot(out: &zx_pack::BuildOutput, file: &str) -> Game {
    let model = Model::Spectrum128k;
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
    m.load_file(file, out.file(file).unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..4000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "{file}: did not start");
    g
}

/// games/skerry/gen holds what ferrite_games::skerry makes (SKERRY_GEN=1
/// writes it).
#[test]
fn skerry_generated_sources_are_current() {
    let dir = ferrite_games::games_dir().join("skerry");
    if std::env::var_os("SKERRY_GEN").is_some() {
        skerry::write_gen_in(&dir);
    }
    for (path, data) in skerry::assets() {
        let on_disk = std::fs::read(dir.join(&path)).unwrap_or_default();
        assert!(on_disk == data, "games/skerry/{path} is stale: run with SKERRY_GEN=1");
    }
}

/// The BASIC game builds, boots, shows its title and flies its attract
/// mode.
#[test]
fn skerry_bas_builds_and_flies() {
    let out = build_bas();
    let mut g = boot(&out, "skerryb.tap");
    // the stack (the manifest's stack_size = 256 below main's entry):
    // painted below where it is now, then the deepest byte written after
    // the title and the attract mode's flight
    let top = g.m.cpu().sp as usize + 2;
    let size = 256usize;
    let paint = |g: &mut Game| {
        let sp = g.m.cpu().sp as usize;
        for a in top - size..sp.saturating_sub(2) {
            g.m.poke(a as u16, 0xA5);
        }
    };
    paint(&mut g);
    assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
    assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000), "no attract mode");
    g.run(1500);
    let a = g.sym("_plane");
    let h = (g.m.peek(a + 7) as u16 | (g.m.peek(a + 8) as u16) << 8) as f64;
    let low = (top - size..top).find(|&a| g.m.peek(a as u16) != 0xA5).unwrap_or(top);
    let depth = top - low;
    eprintln!("BASIC attract: h {h} m, lives {}; the stack's deepest {depth} of {size} bytes", g.peek("_lives"));
    std::fs::create_dir_all(shots_dir()).unwrap();
    assert!(h > 50.0, "the BASIC pilot did not climb: {h}");
    assert!(depth + 64 <= size, "the stack ({depth} bytes deep) leaves under 64 bytes of its {size}");
}

/// Both builds' reports and symbols (SKERRY_DUMP), for the sizes.
#[test]
#[ignore]
fn skerry_dump_both() {
    build_c();
    build_bas();
}

/// The game's globals compared at every update (C and BASIC: the same
/// names): lives, game_over, target, landed_on, last_score, air, msg_t,
/// dirty (bytes), score (3), ticks and leg (words), the island flags'
/// effect being the picture. (msg is a pointer in C and a number in
/// BASIC: its timer and the panel's dirty count stand for it.)
const GLOBALS: [(&str, u16); 11] = [
    ("_lives", 1),
    ("_game_over", 1),
    ("_target", 1),
    ("_landed_on", 1),
    ("_last_score", 1),
    ("_air", 1),
    ("_msg_t", 1),
    ("_dirty", 1),
    ("_score", 3),
    ("_ticks", 2),
    ("_leg", 2),
];

/// One run's trace: at every `_frame` call (an update) the controls
/// (in_now, in_new), the elapsed frames and the globals; after every
/// physics step (fl_step's return) the plane (fl_state, 48 bytes); the
/// update work (T, fr_update's return to its next call) and the frames
/// the run took.
#[derive(Default)]
struct Trace {
    updates: Vec<(u8, u8, u8, Vec<u8>)>,
    /// the plane at each update's call (after the last update's steps)
    entry: Vec<Vec<u8>>,
    steps: Vec<Vec<u8>>,
    work: Vec<u32>,
    frames: u64,
}

/// Run `g` (in a game already started) for `updates` updates, tracing.
/// `shots`: update numbers at which to keep the picture (the frame after
/// that update's call).
/// The picture the game finished last, as its screen's 6,912 bytes: with
/// the Kit's double buffer (db_on), the screen waiting for the flip
/// (flip_req), else the one shown. (Read from memory at an update's
/// start, it is the previous update's picture whatever the frame timing:
/// the framebuffer at a frame's end would show C and BASIC a flip apart.)
fn last_picture(g: &Game) -> Vec<u8> {
    let other = if g.peek("flip_req") != 0 { 0 } else { 1 };
    let buf = if g.peek("db_on") != 0 { (g.peek("draw_buf") ^ other) & 1 } else { 0 };
    g.m.ram_bank(if buf == 0 { 5 } else { 7 })[..6912].to_vec()
}

/// A screen's bytes as 256 x 192 ARGB pixels (FLASH not shown).
fn screen_argb(s: &[u8]) -> Vec<u32> {
    let colour = |i: u8, bright: bool| {
        let v: u32 = if bright { 0xFF } else { 0xCD };
        let on = |b: u8| if i & b != 0 { v } else { 0 };
        0xFF00_0000 | on(2) << 16 | on(4) << 8 | on(1)
    };
    let mut px = vec![0u32; 256 * 192];
    for y in 0..192usize {
        for cx in 0..32usize {
            let byte = s[(y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2 | cx];
            let attr = s[6144 + (y >> 3) * 32 + cx];
            for bit in 0..8 {
                let ink = byte & (0x80 >> bit) != 0;
                px[y * 256 + cx * 8 + bit] = colour(if ink { attr & 7 } else { attr >> 3 & 7 }, attr & 0x40 != 0);
            }
        }
    }
    px
}

fn trace(g: &mut Game, updates: usize, shots: &[usize]) -> (Trace, Vec<Vec<u8>>) {
    let frame_at = g.sym("_frame");
    let step_at = g.sym("fl_step");
    let (top, after) = (g.sym("fr_update"), g.sym("fr_update.go"));
    let plane = g.sym("_plane");
    let globals: Vec<(u16, u16)> = GLOBALS.iter().map(|(n, len)| (g.sym(n), *len)).collect();
    let frame_len = g.model.frame_tstates() as u64;
    let mut bps = vec![frame_at, step_at, top, after];
    let mut step_ret: Option<u16> = None;
    let mut t = Trace::default();
    let mut pictures = Vec::new();
    let mut start: Option<u64> = None;
    let f0 = g.m.frame_count();
    let mut last_hit: Option<u16> = None;
    g.m.set_breakpoints(&bps);
    while t.updates.len() < updates {
        let st = g.m.run_frame();
        let pc = g.m.cpu().pc;
        let now = g.m.frame_count() * frame_len + g.m.frame_tstate() as u64;
        if !st.breakpoint {
            // (a frame that ends on a breakpoint's instruction: the next
            // frame starts by running it, so it is taken as a hit here)
            if !bps.contains(&pc) {
                continue;
            }
        }
        // (one hit per pass: a stop at a breakpoint, and the same place
        // again because the frame ended there or an interrupt was taken
        // before its instruction ran, are one hit; real passes of a
        // place have another breakpoint's hit between them)
        if last_hit == Some(pc) {
            continue;
        }
        last_hit = Some(pc);
        if pc == frame_at {
            let el = (g.m.cpu().af >> 8) as u8;
            let mut gl = Vec::new();
            for &(a, len) in &globals {
                for i in 0..len {
                    gl.push(g.m.peek(a + i));
                }
            }
            t.updates.push((g.peek("in_now"), g.peek("in_new"), el, gl));
            t.entry.push((0..48).map(|i| g.m.peek(plane + i)).collect());
            if shots.contains(&(t.updates.len() - 1)) {
                pictures.push(last_picture(g));
            }
        } else if pc == step_at {
            if step_ret.is_none() {
                let sp = g.m.cpu().sp;
                let r = g.m.peek(sp) as u16 | (g.m.peek(sp + 1) as u16) << 8;
                step_ret = Some(r);
                bps.push(r);
                g.m.set_breakpoints(&bps);
            }
        } else if t.updates.is_empty() {
            // (before the first update's call: the update running when
            // the trace began is not traced)
        } else if Some(pc) == step_ret {
            t.steps.push((0..48).map(|i| g.m.peek(plane + i)).collect());
        } else if pc == after {
            start = Some(now);
        } else if pc == top
            && let Some(s) = start.take()
        {
            t.work.push((now - s) as u32);
        }
    }
    g.m.set_breakpoints(&[]);
    t.frames = g.m.frame_count() - f0;
    (t, pictures)
}

/// The Kit's recording (replay.asm's format) of a trace's updates: the
/// random seed, runs of (count, in_now | (elapsed - 1) << 5), 0.
fn recording(seed: [u8; 2], t: &Trace) -> Vec<u8> {
    let mut r = seed.to_vec();
    let mut runs: Vec<(u8, u8)> = Vec::new();
    for &(now, _, el, _) in &t.updates {
        let b = (now & 0x1F) | (el - 1) << 5;
        match runs.last_mut() {
            Some((n, last)) if *last == b && *n < 255 => *n += 1,
            _ => runs.push((1, b)),
        }
    }
    for (n, b) in runs {
        r.push(n);
        r.push(b);
    }
    r.push(0);
    r
}

/// Boot a build, put a recording in its buffer as the last game (the
/// attract mode's replay, in the pilot's mode) and start the replay.
fn replay(out: &zx_pack::BuildOutput, file: &str, rec: &[u8]) -> Game {
    let mut g = boot(out, file);
    assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "{file}: no title");
    let buf = g.sym("REC_BUF");
    for (i, &b) in rec.iter().enumerate() {
        g.m.poke_ram_bank(0, buf - 0xC000 + i as u16, b);
    }
    g.poke("fe_rec_mode", 1);
    assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000), "{file}: no attract mode");
    assert_eq!(g.peek("rec_state"), ferrite_games::front_end::REC_PLAY, "{file}: not replaying");
    g
}

/// The Kit's own asm, no game language: fl_init with the Tern, the plane
/// put where spawn puts it, then for each recorded update fl_controls
/// and fl_run, a frame at a time (fl_run is the same for any pattern of
/// elapsed frames: flight_kit_flight.rs); the plane after every step, and
/// after every update.
fn asm_steps(tern: &[u8], t: &Trace, steps: usize) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    use ferrite_games::kit_support::{self, Cpu};
    const STATE: u16 = 0xBC00;
    const CRAFT: u16 = 0xBC40;
    let a = kit_support::assemble(
        "
frames  equ $5B00
scr_hi  equ $5B0D
MX_QSQ  equ $A000
MX_SIN  equ $A400
GX_TAB  equ $A800
SD_VARS equ $AD00
SD_ROWS equ $AE00
SD_TRIG equ $B600
FL_VARS equ $B800
WD_VARS equ $B900
        org $6400
start:  jp mx_init
        include \"maths.asm\"
        include \"pixel.asm\"
        include \"solid.asm\"
        include \"cells.asm\"
        include \"flight.asm\"
        include \"world.asm\"
code_end:
        assert code_end <= MX_QSQ
",
    );
    let mut cpu = Cpu::new(&a);
    cpu.call_sym("start");
    for (i, b) in tern.iter().enumerate() {
        cpu.poke(CRAFT + i as u16, *b);
    }
    cpu.cpu.ix = STATE;
    cpu.cpu.hl = CRAFT;
    cpu.call_sym("fl_init");
    for (o, m) in [(0u16, 8000u16), (3, 7760)] {
        cpu.poke(STATE + o + 1, m as u8);
        cpu.poke(STATE + o + 2, (m >> 8) as u8);
    }
    let mut out = Vec::new();
    let mut ends = Vec::new();
    'all: for &(now, new, el, _) in &t.updates {
        cpu.cpu.ix = STATE;
        cpu.set_a(now);
        cpu.cpu.de = new as u16;
        cpu.call_sym("fl_controls");
        for _ in 0..el {
            let s0 = cpu.word(STATE + 32);
            cpu.cpu.ix = STATE;
            cpu.set_a(1);
            cpu.call_sym("fl_run");
            if cpu.word(STATE + 32) != s0 {
                out.push((0..48).map(|i| cpu.peek(STATE + i)).collect());
                if out.len() == steps {
                    break 'all;
                }
            }
        }
        ends.push((0..48).map(|i| cpu.peek(STATE + i)).collect());
    }
    (out, ends)
}

/// Two pictures side by side (C left, BASIC right), as a PNG.
fn side_by_side(w: usize, h: usize, left: &[u32], right: &[u32]) -> Vec<u8> {
    let mut px = vec![0xFF20_2020u32; (2 * w + 8) * h];
    for y in 0..h {
        px[y * (2 * w + 8)..y * (2 * w + 8) + w].copy_from_slice(&left[y * w..(y + 1) * w]);
        px[y * (2 * w + 8) + w + 8..(y + 1) * (2 * w + 8)].copy_from_slice(&right[y * w..(y + 1) * w]);
    }
    zx_gfx::Image::from_argb(2 * w + 8, h, &px).scaled(2).encode_png()
}

/// The replay parity test (FLIGHT.md §6): the C pilot's flight in the
/// attract mode is traced and made a recording (the Kit's rec_ format);
/// the recording is replayed through the C build, the BASIC build and
/// the Kit's asm alone. The plane (fl_state) is equal after every
/// physics step in all three, and the game's globals at every update in
/// C and BASIC; the mean update work of BASIC is within 3 % of C's.
/// The pictures finished before chosen updates: equal screen bytes in C
/// and BASIC, and side by side as PNGs.
#[test]
fn skerry_replay_parity_c_basic_asm() {
    const UPDATES: usize = 700;
    let (c, bas) = (build_c(), build_bas());
    // the C pilot's flight
    let mut g = boot(&c, "skerry.tap");
    assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
    assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000), "no attract mode");
    assert_eq!(g.peek("rec_state"), ferrite_games::front_end::REC_RECORD);
    let buf = g.sym("REC_BUF") - 0xC000;
    let seed = [g.m.ram_bank(0)[buf as usize], g.m.ram_bank(0)[buf as usize + 1]];
    let (orig, _) = trace(&mut g, UPDATES, &[]);
    let tern: Vec<u8> = (0..18).map(|i| g.m.peek(g.sym("tern") + i)).collect();
    let rec = recording(seed, &orig);
    eprintln!("the recording: {} updates, {} steps, {} bytes", orig.updates.len(), orig.steps.len(), rec.len());
    // replayed: C, BASIC
    let shots = [40usize, 120, 260, 420, 600];
    let mut gc = replay(&c, "skerry.tap", &rec);
    let (tc, pc) = trace(&mut gc, UPDATES, &shots);
    let mut gb = replay(&bas, "skerryb.tap", &rec);
    let (tb, pb) = trace(&mut gb, UPDATES, &shots);
    let min_steps = orig.steps.len().min(tc.steps.len()).min(tb.steps.len());
    assert!(min_steps > 2 * UPDATES, "too few steps: {min_steps}");
    for k in 0..min_steps {
        assert_eq!(tc.steps[k], orig.steps[k], "C replay differs from the C flight at step {k}");
        assert_eq!(tb.steps[k], tc.steps[k], "BASIC differs from C at step {k}");
    }
    for k in 0..UPDATES {
        assert_eq!(tb.updates[k], tc.updates[k], "BASIC's update {k} differs from C's (in_now, in_new, elapsed, globals)");
        assert_eq!(tb.entry[k], tc.entry[k], "BASIC's plane differs from C's at update {k}");
    }
    // the asm alone (the craft pointer, +35, is the harness's own; the
    // frames carried, frac at +34, are compared where an update ends:
    // fl_run frame by frame carries them at other moments)
    let (asm, ends) = asm_steps(&tern, &tc, min_steps);
    assert_eq!(asm.len(), min_steps);
    for k in 0..min_steps {
        let (a, b) = (&asm[k], &tc.steps[k]);
        let same = (0..48).filter(|&i| !(34..=36).contains(&i)).all(|i| a[i] == b[i]);
        assert!(same, "the Kit's asm differs from C at step {k}:\n asm {a:02X?}\n   C {b:02X?}");
    }
    for k in 0..ends.len().min(tc.entry.len() - 1) {
        let (a, b) = (&ends[k], &tc.entry[k + 1]);
        let same = (0..48).filter(|&i| i != 35 && i != 36).all(|i| a[i] == b[i]);
        assert!(same, "the Kit's asm differs from C after update {k}:\n asm {a:02X?}\n   C {b:02X?}");
    }
    let mean = |w: &[u32]| w.iter().map(|&x| x as f64).sum::<f64>() / w.len() as f64;
    let (mc, mb) = (mean(&tc.work), mean(&tb.work));
    let ups = |t: &Trace| t.updates.len() as f64 * 50.0 / t.frames as f64;
    let max_h = tc.steps.iter().map(|s| s[7] as u16 | (s[8] as u16) << 8).max().unwrap();
    let line = format!(
        "Skerry Post replay parity ({UPDATES} updates, {min_steps} physics steps, recording {} bytes, highest {max_h} m): \
         fl_state equal at every step in C, BASIC and asm; globals equal at every update in C and BASIC.\n\
         Update work, mean: C {mc:.0} T, BASIC {mb:.0} T ({:+.2} %); C {} frames ({:.2} updates/s), BASIC {} frames ({:.2} updates/s)\n",
        rec.len(),
        (mb - mc) * 100.0 / mc,
        tc.frames,
        ups(&tc),
        tb.frames,
        ups(&tb)
    );
    eprint!("{line}");
    let dir = shots_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("skerry-parity.txt"), &line).unwrap();
    assert_eq!(pc.len(), shots.len());
    for (i, (l, r)) in pc.iter().zip(&pb).enumerate() {
        std::fs::write(dir.join(format!("skerry-c-vs-bas-{}.png", shots[i])), side_by_side(256, 192, &screen_argb(l), &screen_argb(r))).unwrap();
        let diff = l.iter().zip(r).filter(|(a, b)| a != b).count();
        assert_eq!(diff, 0, "the picture before update {}: {diff} of the screen's bytes differ in C and BASIC", shots[i]);
    }
    assert!((mb - mc).abs() / mc < 0.03, "BASIC's mean update work is not within 3 % of C's: {mb:.0} vs {mc:.0}");
}

/// The parity test's second recording, written by hand (not a pilot's;
/// replayed as the attract mode's last game, so in mode 1, which Skerry
/// only stores): the throttle opened (SPACE+Q), the run,
/// pulls up (A), then pushes the nose down (Q) into the sea: the crash,
/// the message, a plane lost and the respawn on Ness, then a second
/// take-off run. C and BASIC equal at every step and update.
#[test]
fn skerry_replay_parity_crash_and_respawn() {
    const FIRE: u8 = 16;
    const UP: u8 = 8;
    const DOWN: u8 = 4;
    let mut ups: Vec<(u8, u8)> = Vec::new();
    let mut add = |n: usize, now: u8, el: u8| ups.extend(std::iter::repeat_n((now, el), n));
    add(40, FIRE | UP, 4); // the throttle open
    add(90, 0, 4); // the run
    add(30, DOWN, 4); // the nose up: off
    add(60, 0, 5); // climbing (late updates: 5 frames)
    add(80, UP, 4); // the nose down: into the sea
    add(60, 0, 4); // the crash, the respawn
    add(40, FIRE | UP, 3);
    add(100, 0, 4);
    let t = Trace { updates: ups.iter().map(|&(n, e)| (n, 0, e, Vec::new())).collect(), ..Default::default() };
    let rec = recording([0x34, 0x12], &t);
    let (c, bas) = (build_c(), build_bas());
    let run = |out: &zx_pack::BuildOutput, file: &str| {
        let mut g = replay(out, file, &rec);
        trace(&mut g, ups.len() - 1, &[])
    };
    let ((tc, _), (tb, _)) = (run(&c, "skerry.tap"), run(&bas, "skerryb.tap"));
    for k in 0..tc.updates.len() {
        assert_eq!(tb.updates[k], tc.updates[k], "BASIC's update {k} differs from C's");
        assert_eq!(tb.entry[k], tc.entry[k], "BASIC's plane differs from C's at update {k}");
    }
    let sn = |t: &Trace, k: usize| t.steps.get(k).map(|s| s[32] as u16 | (s[33] as u16) << 8);
    for k in 0..tc.steps.len().min(tb.steps.len()) {
        if tb.steps[k] != tc.steps[k] {
            eprintln!("steps C {:?}\n steps B {:?}", (k.saturating_sub(4)..k + 4).map(|i| sn(&tc, i)).collect::<Vec<_>>(), (k.saturating_sub(4)..k + 4).map(|i| sn(&tb, i)).collect::<Vec<_>>());
        }
        assert_eq!(tb.steps[k], tc.steps[k], "BASIC differs from C at step {k}");
    }
    assert_eq!(tc.steps.len(), tb.steps.len(), "steps");
    let lives: Vec<u8> = tc.updates.iter().map(|u| u.3[0]).collect();
    let max_h = tc.steps.iter().map(|s| s[7] as u16 | (s[8] as u16) << 8).max().unwrap();
    eprintln!("crash recording: {} updates, {} steps, highest {max_h} m, lives {} -> {}", tc.updates.len(), tc.steps.len(), lives[0], lives[lives.len() - 1]);
    assert!(max_h >= 10, "the plane did not take off: {max_h} m");
    assert_eq!(lives[lives.len() - 1], 2, "the crash did not cost a plane");
}

/// The panel layout tool's preview (ferrite_games::flight::panel_screen:
/// the Kit's pn_ routines on a flat Z80, with the panel item of
/// games/skerry/gfx/skerry.zxa) equals the C game's own frame: in the
/// attract mode, the picture finished before an update (drawn from the
/// plane as it was at the update before: frame() draws, then flies) has
/// the preview's bytes in every instrument's cells, for the values
/// main.c's draw_panel gives that plane (bars and lights: the
/// attributes). Ten updates, climbing and turning.
#[test]
fn panel_preview_equals_the_games_frame() {
    use ferrite_games::flight::{self, Panel};
    let dir = ferrite_games::games_dir().join("skerry");
    let doc = zx_assets::text::parse(&std::fs::read_to_string(dir.join("gfx/skerry.zxa")).unwrap()).unwrap();
    let panel = Panel::from_lines(&flight::stub(&doc, "panel").unwrap().lines).unwrap();
    let glyphs = flight::glyph_planes(&std::fs::read_to_string(dir.join("gen/glyphs.asm")).unwrap()).unwrap();
    let strip = b"N...:...E...:...S...:...W...:...";
    let out = build_c();
    let mut g = boot(&out, "skerry.tap");
    assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
    assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000), "no attract mode");
    let frame_at = g.sym("_frame");
    let plane = g.sym("_plane");
    g.m.set_breakpoints(&[frame_at]);
    let mut prev: Option<Vec<u8>> = None;
    let (mut hits, mut checked, mut frames) = (0, 0, 0);
    while checked < 10 && frames < 20_000 {
        frames += 1;
        if !g.m.run_frame().breakpoint || g.m.cpu().pc != frame_at {
            continue;
        }
        hits += 1;
        let now: Vec<u8> = (0..48).map(|i| g.m.peek(plane + i)).collect();
        if let Some(p) = prev.as_ref().filter(|_| hits % 40 == 0) {
            let r16 = |o: usize| p[o] as u16 | (p[o + 1] as u16) << 8;
            let psi_hi = p[14];
            // main.c's draw_panel: spd, alt, hdg, tape, thr, stall
            let values = [r16(9) >> 7, r16(7), (psi_hi as u16 * 45) >> 5, psi_hi as u16, p[25] as u16, (p[31] & 2) as u16];
            let want = flight::panel_screen(&panel, &values, &glyphs, strip);
            let got = last_picture(&g);
            for inst in &panel.insts {
                for c in inst.col as usize..(inst.col + inst.width) as usize {
                    let row = inst.row as usize;
                    let attr = 6144 + row * 32 + c;
                    assert_eq!(got[attr], want[attr], "{} (values {values:?}): the attribute of cell {c},{row}", inst.name);
                    // (bars and lights are attributes: their cells'
                    // pixels are the game's labels)
                    if matches!(inst.show.as_str(), "bar" | "light") {
                        continue;
                    }
                    for line in 0..8 {
                        let y = row * 8 + line;
                        let a = (y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2 | c;
                        assert_eq!(got[a], want[a], "{} (values {values:?}): cell {c},{row}, line {line}", inst.name);
                    }
                }
            }
            eprintln!("update {hits}: spd, alt, hdg, tape, thr, stall {values:?}: equal");
            checked += 1;
        }
        prev = Some(now);
        // (the breakpoint's instruction: step past it on the next frame)
        g.m.set_breakpoints(&[]);
        g.m.run_frame();
        frames += 1;
        g.m.set_breakpoints(&[frame_at]);
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(checked, 10, "{hits} updates in {frames} frames");
}
