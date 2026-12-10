//! Kit's front end (games/kit/front.asm) in the demos, Swarm and Rooms,
//! on the emulated 48K and 128K: the whole loop a player sees.
//!
//! * the title page (the game's picture, the menu, the controls in use,
//!   the ticker);
//! * REDEFINE KEYS: five new keys, which then steer the game (48K);
//! * CONTROLS: the next control method each time (on the 48K round all
//!   seven back to the keyboard; the 128K stays on Kempston);
//! * START GAME: a player's game (recorded), steered by a script through
//!   the new keys (48K) or the Kempston joystick (128K), ended with a
//!   score above the table's best;
//! * the hi-score entry: initials typed (48K) or by the letter wheel
//!   (128K, the joystick), into the table; the hi-score page;
//! * SAVE SCORES to tape (the ROM's SA-BYTES through the guard): a CODE
//!   file named after the game, the Kit's block (magic, version, length,
//!   checksum) around the table; LOAD SCORES puts it back;
//! * the attract mode: the player's game replayed from its recording,
//!   to the same state as it was played (RAM and both screens, but for
//!   the front end's own variables and the clock), update by update;
//! * no overrun in all of it.
//!
//! Screenshots of each step go to `harness::shots_dir()`
//! (`<game>-k5-<step>-<model>.png`), with front_end-demos-report.txt.

use ferrite_games::harness::{shots_dir, Game};
use ferrite_games::front_end::*;
use ferrite_games::{loworbit, rooms, swarm};
use zx::{JoystickKind, Key, Machine, Model, Options};

fn build(p: ferrite_games::project::Project) -> zx_pack::BuildOutput {
    let m = p.manifest().unwrap();
    p.build(&m).unwrap_or_else(|e| panic!("{e:?}")).output
}

/// Load the game's tape (fast) and run to its main.
fn boot(out: &zx_pack::BuildOutput, tap: &str, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
    m.load_file(tap, out.file(tap).unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..4000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "{model:?}: did not start");
    g.m.tape_eject();
    g
}

fn opt_sym(g: &Game, name: &str) -> Option<u16> {
    g.symbols.iter().find(|(n, _)| n == name).map(|(_, a)| *a)
}

/// The text of the shown screen, row by row.
fn rows(g: &Game) -> Vec<String> {
    (0..24).map(|r| row_text(g, r)).collect()
}

fn shows(g: &Game, s: &str) -> bool {
    rows(g).iter().any(|l| l.contains(s))
}

fn status(g: &Game) -> String {
    row_text(g, 22).trim().to_string()
}

/// Run until the screen shows `text` (at most `max` frames).
fn until_shows(g: &mut Game, text: &str, max: usize) -> bool {
    for _ in 0..max {
        if shows(g, text) {
            return true;
        }
        g.m.run_frame();
    }
    false
}

/// Run while the status line shows `text` (at most `max` frames): the
/// frames it took.
fn while_status(g: &mut Game, text: &str, max: usize) -> usize {
    for n in 0..max {
        if status(g) != text {
            return n;
        }
        g.m.run_frame();
    }
    max
}

fn shot(g: &Game, game: &str, step: &str) {
    g.shot(&format!("{game}-k5-{step}"));
}

/// The tape's blocks (TAP: length, flag, ..., checksum).
fn tap_blocks(tap: &[u8]) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    let mut i = 0;
    while i + 2 <= tap.len() {
        let n = u16::from_le_bytes([tap[i], tap[i + 1]]) as usize;
        v.push(tap[i + 2..i + 2 + n].to_vec());
        i += 2 + n;
    }
    v
}

/// The game's state for the replay's comparison: the screen and RAM from
/// $5B00 (bank 0 at $C000) and, on the 128K, bank 7 (the second screen),
/// but for the front end's own (Kit's blocks and code with its patched
/// calls, $65C0 up to the game's code at $7600; saving's code and
/// buffers and the recording in bank 0; in_force, the replay's way in),
/// the stacks and the clock (frames, the frame module's telemetry, the
/// ISR's return address).
fn state(g: &Game) -> Vec<(u32, u8)> {
    let k5 = ["IN2_VARS", "REC_VARS", "SCN_VARS", "UI_VARS", "HS_TAB", "HS_VARS", "SAV_VARS", "FE_VARS"].iter().map(|n| g.sym(n)).min().unwrap();
    let mut skip: Vec<(u16, u16)> = vec![
        (k5, g.sym("SCN_FADE") + 256),
        (g.sym("SAV_SYS"), g.sym("REC_BUF")),
        (g.sym("REC_BUF"), g.sym("REC_BUF") + g.sym("REC_SIZE")),
        (g.sym("STACK_TOP") - 256, g.sym("STACK_TOP")),
    ];
    if let Some(r) = opt_sym(g, "kit_isr.ret") {
        skip.push((r + 1, r + 3));
    }
    // (and the SP the interrupt found: where it struck depends on how
    // the updates fall on the frames, as with the clock)
    if let Some(r) = opt_sym(g, "isr_sp") {
        skip.push((r, r + 2));
    }
    // (and the C functions' static frames, which zxc overlays: locals
    // are dead between calls, and a byte no function has written since
    // the game started holds what came before it)
    if let Some(f) = opt_sym(g, "__zxc_frames") {
        let end = g.symbols.iter().map(|(_, a)| *a).filter(|&a| a > f).min().unwrap_or(f);
        skip.push((f, end));
    }
    // (the replay's controls go in through in_force, from the keyboard's
    // place: in_mode is CTRL_KEYS while it plays; the animated renderer's interrupt
    // stack holds the return addresses of whatever ran; MIRROR_BUF is
    // kit_mirror's scratch, where a 128K's ROM 1 interrupt routine keeps
    // its variables ($5B00-$5BFF) while the ROM saves)
    for n in ["in_force", "in_mode"] {
        let f = g.sym(n);
        skip.push((f, f + 1));
    }
    let mb = g.sym("MIRROR_BUF");
    skip.push((mb, mb + 1024));
    if let Some(s) = opt_sym(g, "SPR_ISTACK") {
        skip.push((s, s + 128));
    }
    // (Rooms' telemetry for its tests and the map module's room-change
    // time: frames, counted since the machine started)
    for (n, len) in [
        ("frames", 2),
        ("last_frame", 1),
        ("overruns", 2),
        ("isr_time", 2),
        ("fr_updates", 2),
        ("fr_last", 1),
        ("fr_spare", 2),
        ("fr_wait", 2),
        ("_room_changes", 2),
        ("_last_change", 1),
        ("room_time", 1),
        ("room_t0", 1),
    ] {
        if let Some(a) = opt_sym(g, n) {
            skip.push((a, a + len));
        }
    }
    let kept = |a: u16| (0x4000..0x5B00).contains(&a) || !skip.iter().any(|&(x, y)| a >= x && a < y);
    let mut v: Vec<(u32, u8)> = (0x4000u32..0x10000).filter(|&a| kept(a as u16)).map(|a| (a, g.m.peek(a as u16))).collect();
    if g.model == Model::Spectrum128k {
        v.extend(g.m.ram_bank(7).iter().enumerate().map(|(i, &b)| (0x7_0000 + i as u32, b)));
    }
    v
}

/// FNV-1a over a state (addresses and bytes).
fn hash(v: &[(u32, u8)]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &(a, b) in v {
        for x in a.to_le_bytes().into_iter().chain([b]) {
            h = (h ^ x as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

fn differ(a: &[(u32, u8)], b: &[(u32, u8)], g: &Game) -> Vec<String> {
    let mut syms: Vec<(u16, &str)> = g.symbols.iter().filter(|(n, _)| !n.contains('.')).map(|(n, a)| (*a, n.as_str())).collect();
    syms.sort();
    a.iter()
        .zip(b)
        .filter(|(x, y)| x != y)
        .take(12)
        .map(|(x, y)| {
            let near = if x.0 < 0x10000 { syms.iter().rev().find(|(s, _)| *s as u32 <= x.0).map_or(String::new(), |(s, n)| format!(" {n}+{}", x.0 - *s as u32)) } else { " (bank 7)".into() };
            format!("{:05X}{near}: {:02X} -> {:02X}", x.0, x.1, y.1)
        })
        .collect()
}

/// The controls a script holds at tick n: in_now's bits (right 1, left
/// 2, down 4, up 8, fire 16).
fn script(n: usize) -> u8 {
    match n {
        0..=39 => 1,
        40..=44 => 16,
        45..=89 => 2 | if n % 10 < 3 { 16 } else { 0 },
        90..=149 => 1 | if n % 8 < 2 { 16 } else { 0 },
        150..=199 => 0,
        200..=259 => 2,
        _ => 1 | if n % 12 < 3 { 16 } else { 0 },
    }
}

/// The redefined keys: right, left, down, up, fire (ui_redefine's order).
const KEYS: [Key; 5] = [Key::L, Key::K, Key::J, Key::I, Key::M];

/// Hold the controls `bits` (the keys that change only: Machine::key
/// counts presses).
fn hold(g: &mut Game, bits: u8, joystick: bool, held: &mut u8) {
    if joystick {
        g.m.joystick(JoystickKind::Kempston, bits);
    } else {
        for (k, key) in KEYS.iter().enumerate() {
            if (bits ^ *held) & (1 << k) != 0 {
                g.m.key(*key, bits & (1 << k) != 0);
            }
        }
    }
    *held = bits;
}

/// The ticks (updates of the scene) at which the state is compared. At
/// the first, the screens only: a few bytes still hold what came before
/// the game (Kit routines' self-modified operands, the animated renderer's
/// ownership cells, a shot's x with no shot out, the last sound's
/// pointer, the collision module's last point, C locals), which start()
/// need not clear; from the second on, all of the state.
const AT: [u16; 5] = [20, 80, 160, 240, 300];

/// fe_rec_mode after a player's game (FE_PLAYER).
const FE_PLAYER_MODE: u8 = 0;

fn full_loop(game: &str, out: &zx_pack::BuildOutput, model: Model, high: &[u8], file: &str) -> String {
    let mut log = String::new();
    let on128 = model == Model::Spectrum128k;
    let mut g = boot(out, &format!("{game}.tap"), model);
    let o0 = g.word("overruns");

    // The title.
    assert!(until_scene(&mut g, FE_TITLE, 40, 3000), "{model:?}: no title");
    assert!(shows(&g, "START GAME") && shows(&g, "REDEFINE KEYS") && shows(&g, "LOAD SCORES"), "{model:?}: the menu: {:#?}", rows(&g));
    assert_eq!(status(&g), "KEYBOARD", "{model:?}: the controls shown");
    shot(&g, game, "title");

    // REDEFINE KEYS (3): five keys, the page shows them.
    tap(&mut g, Key::N3);
    assert!(until_shows(&mut g, "PRESS A KEY FOR EACH", 100), "{model:?}: the redefine page: {:#?}", rows(&g));
    tap(&mut g, KEYS[0]);
    tap(&mut g, KEYS[1]);
    shot(&g, game, "redefine");
    for k in &KEYS[2..] {
        tap(&mut g, *k);
    }
    assert!(until_scene(&mut g, FE_TITLE, 2, 300), "{model:?}: back to the title");
    assert_eq!(g.peek("in_mode"), 0, "keys");

    // CONTROLS (2): the next method each time.
    tap(&mut g, Key::N2);
    g.run(4);
    assert_eq!(status(&g), "KEMPSTON", "{model:?}: the next control method");
    shot(&g, game, "controls");
    if !on128 {
        let mut seen = vec![status(&g)];
        for _ in 0..6 {
            tap(&mut g, Key::N2);
            g.run(4);
            seen.push(status(&g));
        }
        assert_eq!(seen, ["KEMPSTON", "SINCLAIR 1", "SINCLAIR 2", "CURSOR", "FULLER", "MOUSE", "KEYBOARD"], "{model:?}: the methods");
    }
    let joystick = on128;
    log += &format!("{game} {model:?}: title, redefine keys, controls ({}) ", status(&g));

    // START GAME (1): a player's game, recorded, steered by the script.
    tap(&mut g, Key::N1);
    assert!(until_scene(&mut g, FE_PLAY, 0, 300), "{model:?}: no game");
    assert_eq!(g.peek("rec_state"), REC_RECORD, "{model:?}: the game recorded");
    let mut played = Vec::new();
    let mut moved = false;
    let mut n = 0usize;
    let mut held = 0u8;
    for &t in &AT {
        loop {
            let tick = g.word("scn_ticks") as usize;
            hold(&mut g, script(tick), joystick, &mut held);
            if until_update(&mut g, FE_PLAY, t, 1) {
                break;
            }
            moved |= g.peek("in_now") & 3 != 0;
            n += 1;
            assert!(n < 2000, "{model:?}: tick {t} not reached");
        }
        played.push(state(&g));
        if t == 160 {
            shot(&g, game, "play");
        }
    }
    hold(&mut g, 0, joystick, &mut held);
    assert!(moved, "{model:?}: the redefined keys / the joystick steer");
    // The end: a score above the table's best.
    let score = g.sym("_score");
    let first = high.to_vec();
    for (i, b) in high.iter().enumerate() {
        g.m.poke(score + i as u16, *b);
    }
    g.poke("_game_over", 1);
    assert!(until_scene(&mut g, FE_NAME, 0, 1000), "{model:?}: no hi-score entry (scene {})", g.peek("scn_now"));
    // (a shot in flight may still score while the game goes on after it
    // is over: the score as the game ended it)
    let high: Vec<u8> = (0..high.len() as u16).map(|i| g.m.peek(score + i)).collect();
    let high = &high[..];
    assert!(until_shows(&mut g, "ENTER YOUR INITIALS", 100) && shows(&g, "WELL DONE!"), "{model:?}: the entry page: {:#?}", rows(&g));
    g.run(10);
    shot(&g, game, "name");
    // The initials: typed, or by the letter wheel (up: on; fire: next).
    let name = if joystick {
        let pulse = |g: &mut Game, bits: u8| {
            g.m.joystick(JoystickKind::Kempston, bits);
            g.run(2);
            g.m.joystick(JoystickKind::Kempston, 0);
            g.run(3);
        };
        for ups in [2, 0, 1] {
            for _ in 0..ups {
                pulse(&mut g, zx::JOY_UP);
            }
            pulse(&mut g, zx::JOY_FIRE);
        }
        "CAB"
    } else {
        for k in [Key::F, Key::E, Key::R] {
            tap(&mut g, k);
        }
        "FER"
    };
    assert!(until_scene(&mut g, FE_SCORES, 2, 300), "{model:?}: no hi-score page (scene {}, name {:?}, at {}, pc {}): {:#?}", g.peek("scn_now"), (0..4).map(|i| g.m.peek(g.sym("fe_name") + i)).collect::<Vec<u8>>(), g.peek("ui_at"), g.where_(), rows(&g));
    let tab = g.sym("HS_TAB");
    let size = (g.sym("HS_N") * (g.sym("HS_BYTES") + g.sym("HS_NAME"))) as u16;
    let entry: Vec<u8> = (0..high.len() as u16 + 3).map(|i| g.m.peek(tab + i)).collect();
    assert_eq!(&entry[..high.len()], high, "{model:?}: the new best score first");
    assert!(high >= &first[..], "{model:?}: the score {high:02X?} below the table's best {first:02X?}");
    assert_eq!(&entry[high.len()..], name.as_bytes(), "{model:?}: its initials");
    g.run(20);
    shot(&g, game, "hiscores");
    assert!(shows(&g, name), "{model:?}: the page shows {name}: {:#?}", rows(&g));
    assert_eq!(g.peek("fe_rec_mode"), FE_PLAYER_MODE, "{model:?}: the player's game kept for the attract mode");
    log += &format!("| played (script to tick 300), hi-score {name} ");

    // SAVE SCORES (5) to tape: TAPE READY?, a key, the file.
    tap(&mut g, Key::Space); // (the hi-score page: a key, the title)
    assert!(until_scene(&mut g, FE_TITLE, 2, 300), "{model:?}: no title");
    let table: Vec<u8> = (0..size).map(|i| g.m.peek(tab + i)).collect();
    tap(&mut g, Key::N5);
    assert_eq!(status(&g), "TAPE READY? PRESS A KEY", "{model:?}");
    tap(&mut g, Key::Space);
    let f = while_status(&mut g, "SAVING...", 1500);
    assert_eq!(status(&g), "SAVED", "{model:?}: saved");
    shot(&g, game, "saved");
    let tape = g.m.take_saved_tape().expect("a tape saved");
    let blocks = tap_blocks(&tape);
    assert_eq!(blocks.len(), 2, "{model:?}: a header and a block");
    assert_eq!(&blocks[0][..2], &[0, 3], "a CODE header");
    assert_eq!(&blocks[0][2..12], format!("{file:<10}").as_bytes(), "{model:?}: the name");
    let data = &blocks[1][1..blocks[1].len() - 1];
    assert_eq!(&data[..2], b"FK", "the magic");
    assert_eq!(data[2], 1, "the version");
    assert_eq!(u16::from_le_bytes([data[3], data[4]]) as usize, table.len(), "the length");
    let sum = table.iter().fold(0u16, |s, &b| s.wrapping_add(b as u16));
    assert_eq!(u16::from_le_bytes([data[5], data[6]]), sum, "the checksum");
    assert_eq!(&data[8..], &table[..], "{model:?}: the table");
    // LOAD SCORES (6): the table spoilt first, then loaded back.
    for i in 0..size {
        g.m.poke(tab + i, 0);
    }
    tap(&mut g, Key::N6);
    assert_eq!(status(&g), "TAPE READY? PRESS A KEY", "{model:?}");
    g.m.load_file("scores.tap", &tape).unwrap();
    tap(&mut g, Key::Space);
    let f2 = while_status(&mut g, "LOADING...", 1500);
    assert_eq!(status(&g), "LOADED", "{model:?}: loaded");
    g.m.tape_eject();
    let back: Vec<u8> = (0..size).map(|i| g.m.peek(tab + i)).collect();
    assert_eq!(back, table, "{model:?}: the table loaded back");
    log += &format!("| scores saved to tape ({} bytes, {f} frames) and loaded back ({f2} frames) ", tape.len());

    // The attract mode: the title idle, the hi-scores, then the player's
    // game replayed: the same state, update by update.
    let mut hashes = (0, 0);
    for (k, &t) in AT.iter().enumerate() {
        assert!(until_update(&mut g, FE_ATTRACT, t, 3000), "{model:?}: no replay at tick {t}");
        if t == AT[0] {
            assert_eq!(g.peek("rec_state"), REC_PLAY, "{model:?}: a replay");
            assert_eq!(g.peek("fe_mode"), FE_PLAYER_MODE, "{model:?}: of the player's game");
        }
        let now = state(&g);
        assert_eq!(now.len(), played[k].len());
        // (the screens from the start; all of it once the game has
        // written over what the game before it left: see AT)
        let screens = |v: &[(u32, u8)]| -> Vec<(u32, u8)> { v.iter().copied().filter(|x| x.0 < 0x5B00 || x.0 >= 0x7_0000).collect() };
        let d = if t < AT[1] { differ(&screens(&played[k]), &screens(&now), &g) } else { differ(&played[k], &now, &g) };
        assert!(d.is_empty(), "{model:?}: the replay differs at tick {t}: {d:?}");
        hashes = (hash(&played[k]), hash(&now));
        if t == 160 {
            shot(&g, game, "attract");
        }
    }
    let overruns = g.word("overruns").wrapping_sub(o0);
    assert_eq!(overruns, 0, "{model:?}: frames over");
    assert_eq!(hashes.0, hashes.1);
    log += &format!(
        "| attract mode: the replay's state the same at ticks {AT:?} (state hash at tick {}: {:016x} played, {:016x} replayed); {overruns} overruns\n",
        AT[AT.len() - 1],
        hashes.0,
        hashes.1
    );
    log
}

/// Kit's demo, Low Orbit, the same.
#[test]
fn front_end_full_loop_in_low_orbit() {
    let out = build(loworbit::project());
    let mut report = String::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let line = full_loop("loworbit", &out, model, &[0x00, 0x60, 0x00], "LOWORBIT");
        eprint!("{line}");
        report += &line;
    }
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("front_end-loworbit-report.txt"), report).unwrap();
}

#[test]
fn front_end_full_loop_in_the_demos() {
    let mut report = String::new();
    let demos: [(&str, zx_pack::BuildOutput, &[u8], &str); 2] =
        [("swarm", build(swarm::project()), &[0x00, 0x60, 0x00], "SWARM"), ("rooms", build(rooms::project()), &[0x50], "ROOMS")];
    for (game, out, high, file) in &demos {
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            let line = full_loop(game, out, model, high, file);
            eprint!("{line}");
            report += &line;
        }
    }
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("front_end-demos-report.txt"), report).unwrap();
}
