//! Glimmerwood: the build, loading from tape on 48K and 128K (fast and as a
//! real signal, ROM and turbo loaders), the title and controls, play tests
//! (autopilot, scripted replay, level progression, game over, hi-score
//! entry), performance, and screenshots.

use std::sync::OnceLock;

use ferrite_games::harness::{loop_costs, png, shots_dir, Game};
use ferrite_games::showcase;
use zx::{JoystickKind, Key, Machine, Model, Options, JOY_FIRE, JOY_LEFT, JOY_RIGHT, JOY_UP};

fn out() -> &'static zx_pack::BuildOutput {
    static OUT: OnceLock<zx_pack::BuildOutput> = OnceLock::new();
    OUT.get_or_init(|| {
        let p = showcase::project();
        let m = p.manifest().unwrap();
        let out = p.build(&m).unwrap_or_else(|e| panic!("{e}")).output;
        // Keep the tapes next to the sources (games/showcase/build).
        let dir = ferrite_games::games_dir().join("showcase/build");
        std::fs::create_dir_all(&dir).unwrap();
        for f in &out.files {
            std::fs::write(dir.join(&f.name), &f.data).unwrap();
        }
        std::fs::write(dir.join("report.txt"), out.report.to_string()).unwrap();
        out
    })
}

fn sym(name: &str) -> u16 {
    out().symbols.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no symbol {name}")).1
}

const MODELS: [Model; 2] = [Model::Spectrum48k, Model::Spectrum128k];

/// Start a game from the title (ENTER), optionally on a later level.
fn start(model: Model, level: u8) -> Game {
    start_seeded(model, level, None)
}

/// As start, with the random numbers from `seed` (rnd_seed set at the
/// title) instead of the one main.asm makes from the frame counter and R,
/// which depends on how the tape was loaded.
fn start_seeded(model: Model, level: u8, seed: Option<u16>) -> Game {
    let mut g = Game::boot(model, out(), "glimmerwood.tap");
    if let Some(seed) = seed {
        let a = sym("rnd_seed");
        g.m.poke(a, seed as u8);
        g.m.poke(a + 1, (seed >> 8) as u8);
    }
    g.poke("g_levsel", level);
    g.press(&[Key::Enter], 3);
    // level banner and reveal: wait for play
    for _ in 0..400 {
        g.run(1);
        if g.peek("g_scene") == 1 && g.peek("g_state") == 0 && g.word("g_dbg_loops") > 2 {
            break;
        }
    }
    assert!(g.word("g_dbg_loops") > 2, "{model:?}: the game did not start ({})", g.where_());
    g
}

/// PC is somewhere sensible: our code or data, or the ROM's ISR entry.
fn assert_pc_ok(g: &Game) {
    let pc = g.m.cpu().pc;
    let ok = (sym("start")..sym("code_end")).contains(&pc) || (sym("cold_start")..sym("cold_end")).contains(&pc);
    assert!(ok, "{:?}: PC {pc:04X} ({}) outside the program", g.model, g.where_());
}

// ------------------------------------------------------------------ build

#[test]
fn build_produces_tapes() {
    let out = out();
    let names: Vec<&str> = out.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["glimmerwood.tap", "glimmerwood.tzx"]);
    let r = &out.report;
    eprintln!("{r}");
    assert!(r.turbo_boot.is_some(), "the .tzx has a turbo loader");
    assert!(r.tzx_seconds.unwrap() < r.tap_seconds.unwrap());
    // memory regions stay inside their limits (also asserted in the source)
    for (a, b, limit) in [("data_start", "data_end", 0x8000), ("start", "code_end", 0xB000), ("cold_start", "cold_end", 0xDB00)] {
        eprintln!("{a}..{b}: {:04X}-{:04X} ({} bytes, {} free)", sym(a), sym(b), sym(b) - sym(a), limit - sym(b) as u32);
    }
    let tape = zx_tape::Tape::from_bytes(out.file("glimmerwood.tzx").unwrap(), "glimmerwood.tzx").unwrap();
    assert_eq!(tape.archive_info().title.as_deref(), Some("Glimmerwood"));
}

/// The release copies the desktop and web apps bundle
/// (`games/showcase/glimmerwood.tap` / `.tzx`) are exactly what the
/// sources build: they cannot go stale. `FERRITE_BLESS=1` rewrites them.
#[test]
fn release_tapes_match_the_sources() {
    let dir = ferrite_games::games_dir().join("showcase");
    let bless = std::env::var_os("FERRITE_BLESS").is_some();
    for name in ["glimmerwood.tap", "glimmerwood.tzx"] {
        let fresh = out().file(name).unwrap();
        let path = dir.join(name);
        if bless {
            std::fs::write(&path, fresh).unwrap();
        }
        let kept = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(
            kept == fresh,
            "{} differs from a fresh build of the sources ({} vs {} bytes): rebuild it with \
             FERRITE_BLESS=1 cargo test -p ferrite-games --release --test showcase release_tapes",
            path.display(),
            kept.len(),
            fresh.len()
        );
    }
}

// ---------------------------------------------------------------- loading

/// Load a tape; check the loading screen appears intact and the title
/// scene starts.
fn load(model: Model, file: &str, fast: bool) {
    let what = format!("{model:?} {file} fast={fast}");
    let scr = ferrite_games::screens::loading_screen();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(Options { tape_fast_load: fast, tape_sound: false, ..Default::default() });
    m.load_file(file, out().file(file).unwrap()).unwrap();
    m.set_breakpoints(&[sym("title_scene.loop")]);
    let (mut shown, mut started) = (None, None);
    for f in 0..20000 {
        let st = m.run_frame();
        if shown.is_none() && m.save_screen() == scr {
            shown = Some(f);
        }
        if st.breakpoint {
            started = Some(f);
            break;
        }
    }
    let started = started.unwrap_or_else(|| panic!("{what}: the title never started (PC {:04X})", m.cpu().pc));
    let shown = shown.unwrap_or_else(|| panic!("{what}: loading screen never seen intact"));
    assert!(shown < started);
    let machine = m.peek(sym("machine"));
    assert_eq!(machine, (!model.is_48k_class()) as u8, "{what}: machine detection");
    eprintln!("{what}: loading screen at frame {shown}, title at frame {started} ({:.1} s)", started as f64 / 50.0);
}

#[test]
fn loads_fast_tap_and_tzx_on_48k_and_128k() {
    for model in MODELS {
        load(model, "glimmerwood.tap", true);
        load(model, "glimmerwood.tzx", true);
    }
}

#[test]
fn loads_as_a_real_tape_signal() {
    // ROM loader for the .tap, the turbo loader for the .tzx.
    load(Model::Spectrum48k, "glimmerwood.tap", false);
    load(Model::Spectrum128k, "glimmerwood.tzx", false);
    load(Model::Spectrum48k, "glimmerwood.tzx", false);
}

// ------------------------------------------------------------- title, keys

#[test]
fn title_pages_demo_and_controls() {
    for model in MODELS {
        let mut g = Game::boot(model, out(), "glimmerwood.tap");
        g.run(50);
        g.shot("title");
        // the pages turn and the attract-mode demo starts by itself
        let mut demo = None;
        for f in 0..2000 {
            g.run(1);
            if g.peek("g_tpage") == 2 && f % 50 == 0 {
                g.shot("title-hiscores");
            }
            if g.peek("g_demo") == 1 && g.peek("g_scene") == 2 {
                demo = Some(f);
                break;
            }
        }
        assert!(demo.is_some(), "{model:?}: the demo never started");
        g.run(400);
        g.shot("demo");
        assert_pc_ok(&g);
        // a key ends the demo
        g.press(&[Key::Space], 5);
        g.run(60);
        assert_eq!(g.peek("g_scene"), 0, "{model:?}: back to the title");
        // choose each control method from the menu
        for (key, mode) in [(Key::J, 1), (Key::S, 2), (Key::S, 3), (Key::C, 4), (Key::K, 0)] {
            g.press(&[key], 4);
            g.run(10);
            assert_eq!(g.peek("in_mode"), mode, "{model:?}: {key:?}");
        }
    }
}

/// The title's fireflies fly behind the text: at every turn of the title
/// loop, on every page (menu, story, hi-scores, after a control change),
/// every cell of the tile map holding a glyph shows exactly that glyph in
/// its own colours, while the flies are seen in the free cells.
#[test]
fn title_fireflies_never_cover_text() {
    for model in MODELS {
        let mut g = Game::boot(model, out(), "glimmerwood.tap");
        let (tm, ab, gl) = (sym("TILEMAP"), sym("ATTRBG"), sym("GLYPHS"));
        let lp = sym("title_scene.loop");
        g.m.set_breakpoints(&[lp]);
        let (mut checks, mut seen, mut pages) = (0, 0, std::collections::BTreeSet::new());
        let mut frames = 0;
        while frames < 1150 {
            if !g.m.run_frame().breakpoint {
                frames += 1;
                if frames == 300 {
                    g.m.key(Key::J, true); // a control change redraws the menu
                } else if frames == 304 {
                    g.m.key(Key::J, false);
                }
                continue;
            }
            assert_eq!(g.peek("g_scene"), 0, "{model:?}: left the title");
            pages.insert(g.peek("g_tpage"));
            let mut fly = false;
            for row in 0..24u16 {
                for col in 0..32u16 {
                    let i = (row / 8) * 256 + (row % 8) * 32 + col;
                    let glyph = g.m.peek(tm + i);
                    let px = |n: u16| g.m.peek(0x4000 + (row / 8) * 2048 + n * 256 + (row % 8) * 32 + col);
                    if glyph == 0 {
                        fly |= (0..8).any(|n| px(n) != 0);
                        continue;
                    }
                    for n in 0..8u16 {
                        assert_eq!(px(n), g.m.peek(gl + n * 256 + glyph as u16), "{model:?} frame {frames}: text cell {col},{row} (glyph {glyph}) line {n} covered; flies at {:?}", (0..3u16).map(|s| (g.m.peek(sym("SPR_TAB") + s * 32 + 1), g.m.peek(sym("SPR_TAB") + s * 32 + 2))).collect::<Vec<_>>());
                    }
                    assert_eq!(g.m.peek(0x5800 + row * 32 + col), g.m.peek(ab + i), "{model:?} frame {frames}: text cell {col},{row} recoloured");
                }
            }
            checks += 1;
            seen += fly as u32;
        }
        g.m.set_breakpoints(&[]);
        assert!(pages.len() == 3, "{model:?}: title pages seen {pages:?}");
        assert!(seen * 10 > checks * 9, "{model:?}: fireflies visible in only {seen} of {checks} frames");
        eprintln!("{model:?}: {checks} title frames checked, pages {pages:?}, flies visible in {seen}");
    }
}

/// Pip moves with every control method.
#[test]
fn every_control_method_moves_pip() {
    let model = Model::Spectrum48k;
    let x = |g: &Game| g.m.peek(sym("ENT") + 1);
    let y = |g: &Game| g.m.peek(sym("ENT") + 2);
    type Drive = fn(&mut Game, bool);
    let methods: [(&str, u8, Drive); 5] = [
        ("keys", 0, |g, on| g.m.key(Key::P, on)),
        ("kempston", 1, |g, on| g.m.joystick(JoystickKind::Kempston, if on { JOY_RIGHT } else { 0 })),
        ("sinclair 1", 2, |g, on| g.m.joystick(JoystickKind::Sinclair1, if on { JOY_RIGHT } else { 0 })),
        ("sinclair 2", 3, |g, on| g.m.joystick(JoystickKind::Sinclair2, if on { JOY_RIGHT } else { 0 })),
        ("cursor", 4, |g, on| g.m.joystick(JoystickKind::Cursor, if on { JOY_RIGHT } else { 0 })),
    ];
    for (name, mode, drive) in methods {
        let mut g = start(model, 0);
        g.poke("in_mode", mode);
        g.poke("g_cheat", 1);
        let x0 = x(&g);
        drive(&mut g, true);
        g.run(30);
        drive(&mut g, false);
        assert!(x(&g) > x0 + 10, "{name}: x {x0} -> {}", x(&g));
        // up, with the Kempston bits on the joysticks / Q on the keyboard
        let y0 = y(&g);
        match mode {
            0 => g.press(&[Key::Q], 30),
            1 => {
                g.m.joystick(JoystickKind::Kempston, JOY_UP);
                g.run(30);
                g.m.joystick(JoystickKind::Kempston, 0);
            }
            _ => {}
        }
        if mode <= 1 {
            assert!(y(&g) + 10 < y0, "{name}: y {y0} -> {}", y(&g));
        }
    }
    // redefined keys: Z left, X right, K up, M down, L flare
    let mut g = Game::boot(model, out(), "glimmerwood.tap");
    g.press(&[Key::R], 4);
    for k in [Key::Z, Key::X, Key::K, Key::M, Key::L] {
        g.run(10);
        g.press(&[k], 4);
        g.run(10);
    }
    g.run(60);
    g.press(&[Key::Enter], 3);
    g.run(250);
    g.poke("g_cheat", 1);
    let x0 = x(&g);
    g.press(&[Key::Z], 30);
    assert!(x(&g) + 10 < x0, "redefined left: {x0} -> {}", x(&g));
    let fl = g.peek("g_glow");
    g.press(&[Key::L], 3);
    g.run(2);
    assert!(g.peek("g_flare") > 0 || g.peek("g_glow") < fl, "redefined flare");
}

// -------------------------------------------------------------- play tests

/// The autopilot plays for real (no cheats) for up to four minutes of
/// emulated time: the main loop keeps running, the score goes up, and it
/// lights every lantern of at least the first three gardens by itself
/// (path-finding through the Hedge Maze), until the creatures end the game
/// or the time is up. 48K, 128K and +3, from AUTOPILOT_SEEDS[0] (the same
/// game whichever way the tape loaded).
#[test]
fn autopilot_plays_until_game_over() {
    for model in [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus3] {
        let mut g = start_seeded(model, 0, Some(AUTOPILOT_SEEDS[0]));
        g.poke("g_cheat", 4); // autopilot only
        let mut over = false;
        let (mut last_loops, mut last_frames) = (g.word("g_dbg_loops"), g.word("frames"));
        let mut gardens = Vec::new();
        for second in 0..240 {
            g.run(50);
            assert_pc_ok(&g);
            let frames = g.word("frames");
            assert!(frames.wrapping_sub(last_frames) >= 45, "{model:?}: interrupts stopped at {}", g.where_());
            last_frames = frames;
            if g.peek("g_dbg_level") as usize > gardens.len() {
                gardens.push(second);
            }
            if g.peek("g_scene") != 1 {
                over = true;
                break;
            }
            if second % 4 == 3 {
                // (a jingle or a level's intro holds the loop for up to 3 s)
                let loops = g.word("g_dbg_loops");
                assert!(loops != last_loops, "{model:?}: the main loop stopped at {}", g.where_());
                last_loops = loops;
            }
            if second == 30 {
                g.shot("play-autopilot");
            }
        }
        eprintln!(
            "{model:?}: gardens lit at {gardens:?} s, {} lives lost, score {}, {}",
            g.peek("g_dbg_deaths"),
            g.score(),
            if over { "game over" } else { "still playing after 4 minutes" }
        );
        assert!(gardens.len() >= 3, "{model:?}: only {} gardens lit in {}", gardens.len(), if over { "a whole game" } else { "four minutes" });
        assert!(g.score() > 10000 || over, "{model:?}: score {}", g.score());
        assert_eq!(g.word("g_dbg_over"), 0, "{model:?}: late frames during play");
    }
}

/// Seeds for the autopilot test (start_seeded), so that its games do not
/// depend on the boot path: before the autopilot was fixed, $003E and
/// $0005 (the +3's old 128 BASIC start) lost their way in garden 6, as did
/// $4539, $78DD and $CC5D (and $CC5D in garden 4 on the 48K).
const AUTOPILOT_SEEDS: [u16; 5] = [0x003E, 0x0005, 0x4539, 0x78DD, 0xCC5D];

/// Path-finding: on every garden the autopilot (invulnerable, so that only
/// the way matters, but with its glow to look after) lights every lantern
/// by itself, mazes included, at 50 frames a second: on the 48K, 128K and
/// +3, from each of AUTOPILOT_SEEDS.
#[test]
fn autopilot_finds_its_way_through_every_garden() {
    for model in [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus3] {
        for seed in AUTOPILOT_SEEDS {
            let mut times = Vec::new();
            for level in 0..8u8 {
                let mut g = start_seeded(model, level, Some(seed));
                g.poke("g_cheat", 4 | 1);
                let mut done = None;
                for f in 0..120 * 50 {
                    g.run(1);
                    if g.peek("g_dbg_level") >= 1 {
                        done = Some(f);
                        break;
                    }
                }
                let f = done.unwrap_or_else(|| {
                    let (lant, n) = (sym("LANT"), g.peek("g_nlant"));
                    let lit: Vec<u8> = (0..n as u16).map(|i| g.m.peek(lant + i * 8 + 2)).collect();
                    panic!("{model:?} seed {seed:04X} garden {}: not all lit in 120 s (strengths {lit:?})", level + 1)
                });
                assert_eq!(g.word("g_dbg_over"), 0, "{model:?} seed {seed:04X} garden {}: late frames", level + 1);
                times.push(format!("{:.1}", f as f64 / 50.0));
            }
            eprintln!("{model:?} seed {seed:04X}: every lantern lit in {} s", times.join(", "));
        }
    }
}

/// A fixed input script, played twice from the same tape load, gives the
/// same game (deterministic); its effects are checked.
#[test]
fn scripted_replay_is_deterministic() {
    let script: &[(&[Key], usize)] = &[
        (&[Key::P], 30),
        (&[Key::Q], 20),
        (&[Key::O, Key::Q], 25),
        (&[Key::Space], 3),
        (&[], 40),
        (&[Key::A], 30),
        (&[Key::P, Key::A], 40),
        (&[Key::Space], 3),
        (&[], 30),
        (&[Key::O], 60),
        (&[Key::Q], 40),
    ];
    let play = |model: Model| {
        let mut g = start(model, 0);
        let mut trace = Vec::new();
        for _ in 0..3 {
            for (keys, frames) in script {
                g.press(keys, *frames);
                trace.push((g.m.peek(sym("ENT") + 1), g.m.peek(sym("ENT") + 2), g.peek("g_glow"), g.score()));
            }
        }
        (trace, g.word("frames"), g.peek("g_lives"))
    };
    for model in MODELS {
        let a = play(model);
        let b = play(model);
        assert_eq!(a, b, "{model:?}: two runs of the same script differ");
        // Pip moved about and the flare fired (glow spent)
        let xs: Vec<u8> = a.0.iter().map(|t| t.0).collect();
        assert!(xs.iter().max().unwrap() - xs.iter().min().unwrap() > 30, "{model:?}: {xs:?}");
        eprintln!("{model:?}: replay ends at {:?}", a.0.last().unwrap());
    }
}

/// Lighting every lantern brings the dawn and the next garden; all eight
/// gardens, then the second (harder) night.
#[test]
fn levels_advance_through_all_gardens() {
    for model in MODELS {
        let mut g = start(model, 0);
        g.poke("g_cheat", 1);
        let lant = sym("LANT");
        for level in 0..9u8 {
            assert_eq!(g.peek("g_level"), level % 8, "{model:?}");
            assert_eq!(g.peek("g_night"), level / 8, "{model:?}");
            g.run(30);
            if level < 8 && (level % 3 == 0 || model == Model::Spectrum48k && level == 7) {
                g.shot(&format!("level{}", level + 1));
            }
            // light every lantern (as if Pip had touched them all)
            let n = g.peek("g_nlant");
            for i in 0..n as u16 {
                g.m.poke(lant + i * 8 + 3, 3);
                g.m.poke(lant + i * 8 + 5, 1);
                g.run(12);
            }
            let score = g.score();
            let mut dawn = false;
            for _ in 0..500 {
                g.run(1);
                if g.peek("g_state") == 2 && !dawn {
                    dawn = true;
                    g.run(40);
                    if level == 0 {
                        g.shot("dawn");
                    }
                }
                if dawn && g.peek("g_state") == 0 {
                    break;
                }
            }
            assert!(dawn, "{model:?}: no dawn on level {level}");
            assert!(g.score() > score, "{model:?}: no dawn bonus");
            let loops = g.word("g_dbg_loops");
            for _ in 0..400 {
                g.run(1);
                if g.peek("g_level") != level % 8 && g.word("g_dbg_loops") > loops + 10 {
                    break;
                }
            }
        }
        assert_eq!(g.peek("g_dbg_level"), 9, "{model:?}: levels completed");
        assert_eq!(g.word("g_dbg_over"), 0, "{model:?}: late frames during play");
    }
}

/// Lose every life, then enter initials into the hi-score table (keyboard
/// typing on the 48K, joystick letter selection on the 128K).
#[test]
fn game_over_and_hiscore_entry() {
    for model in MODELS {
        let mut g = start(model, 0);
        // a score worth keeping, one life left, no glow: the light goes out
        g.m.poke(sym("g_score"), 0x02);
        g.m.poke(sym("g_score") + 1, 0x34);
        g.m.poke(sym("g_score") + 2, 0x50);
        g.poke("g_lives", 1);
        g.poke("g_glow", 1);
        let mut over = false;
        for _ in 0..3000 {
            g.run(1);
            if g.peek("g_scene") == 3 {
                over = true;
                break;
            }
        }
        assert!(over, "{model:?}: no game over");
        g.run(60);
        g.shot("gameover");
        // wait for the initials prompt
        for _ in 0..300 {
            g.run(1);
            if g.peek("g_rank") != 0xFF {
                break;
            }
        }
        assert_eq!(g.peek("g_rank"), 0, "{model:?}: rank in the table");
        g.run(20);
        if model == Model::Spectrum48k {
            for k in [Key::F, Key::E, Key::R] {
                g.press(&[k], 4);
                g.run(8);
            }
        } else {
            g.poke("in_mode", 1);
            // F: up 5 times from A; then fire; E: 4 ups; fire; R: 17; fire
            for ups in [5, 4, 17] {
                for _ in 0..ups {
                    g.m.joystick(JoystickKind::Kempston, JOY_UP);
                    g.run(9);
                    g.m.joystick(JoystickKind::Kempston, 0);
                    g.run(2);
                }
                g.m.joystick(JoystickKind::Kempston, JOY_FIRE);
                g.run(4);
                g.m.joystick(JoystickKind::Kempston, 0);
                g.run(8);
            }
        }
        g.shot("hiscore-entry");
        g.run(120);
        let t = sym("hi_table");
        let entry: Vec<u8> = (0..6).map(|i| g.m.peek(t + i)).collect();
        assert_eq!(&entry[..3], &[0x02, 0x34, 0x50], "{model:?}: new top score");
        assert_eq!(&entry[3..], b"FER", "{model:?}: initials");
        // back on the title, on the hi-score page
        for _ in 0..200 {
            g.run(1);
            if g.peek("g_scene") == 0 {
                break;
            }
        }
        g.run(30);
        assert_eq!(g.peek("g_scene"), 0);
        g.shot("hiscore-table");
        let _ = JOY_LEFT;
    }
}

// ------------------------------------------------------------- performance

/// Frame budget during play, every garden, 48K and 128K: the cost of each
/// game-loop iteration (from the return of frame_sync to the next frame)
/// and the per-frame busy share from the emulator's frame usage meter
/// (minus the beeper's idle loop and the autopilot's path-finding, which
/// only fill waiting time; including the ISR's music player). No frame may
/// be dropped.
#[test]
fn frame_budget_holds_50fps() {
    let mut report = String::new();
    for model in MODELS {
        let budget = model.frame_tstates();
        let (mut all_max, mut all_sum, mut all_n) = (0u32, 0u64, 0u64);
        let (mut busy_max, mut busy_sum, mut busy_n) = (0u32, 0u64, 0u64);
        for level in 0..8u8 {
            let mut g = start(model, level);
            // autopilot, endless glow (it keeps flaring), invulnerable (so the
            // creatures crowd round Pip: busier than real play), and no dawn
            // (the autopilot would finish the garden)
            g.poke("g_cheat", 8 | 4 | 2 | 1);
            g.run(100);
            let over0 = g.word("g_dbg_over");
            let costs = loop_costs(&mut g, "game_frame", "game_frame.ontime", 750);
            // per-frame busy share (frame usage), idle beeper loop removed
            let level_now = g.peek("g_level");
            g.m.set_frame_usage(true);
            g.m.set_profiling(true);
            // (the beeper's idle loop and the autopilot's path-finding only
            // fill the time frame_sync waits)
            let idle = [(sym("beeper_idle"), sym("ay_out")), (sym("pf_idle"), sym("pf_end"))];
            let mut fmax = 0u32;
            for _ in 0..250 {
                g.m.reset_profile();
                g.m.run_frame();
                let u = g.m.frame_usage().unwrap().clone();
                let p = g.m.profile().unwrap();
                let idle_t: u32 = idle.iter().flat_map(|&(a, b)| a..b).map(|a| p[a as usize]).sum();
                if g.peek("g_state") == 0 && g.peek("g_level") == level_now {
                    let busy = u.busy - idle_t.min(u.busy);
                    fmax = fmax.max(busy);
                    busy_sum += busy as u64;
                    busy_n += 1;
                }
            }
            g.m.set_profiling(false);
            g.m.set_frame_usage(false);
            busy_max = busy_max.max(fmax);
            let play: Vec<u32> = costs.iter().copied().filter(|&c| c < 1_000_000).collect();
            let max = *play.iter().max().unwrap();
            let avg = play.iter().map(|&c| c as u64).sum::<u64>() / play.len() as u64;
            all_max = all_max.max(max);
            all_sum += play.iter().map(|&c| c as u64).sum::<u64>();
            all_n += play.len() as u64;
            let line = format!(
                "{:<7} garden {}: loop avg {avg:>6} T ({:4.1} %), max {max:>6} T ({:4.1} %); frame busy max {fmax:>6} T ({:4.1} %); late frames {}\n",
                model.id(),
                level + 1,
                100.0 * avg as f64 / budget as f64,
                100.0 * max as f64 / budget as f64,
                100.0 * fmax as f64 / budget as f64,
                g.word("g_dbg_over") - over0
            );
            eprint!("{line}");
            report += &line;
            assert_eq!(g.word("g_dbg_over"), over0, "{model:?} garden {}: dropped frames", level + 1);
            assert!(fmax < budget, "{model:?} garden {}: a frame was busy all through", level + 1);
        }
        let line = format!(
            "{:<7} all gardens: loop avg {} T, max {all_max} T ({:.1} % of {budget}); frame busy avg {:.1} %, max {:.1} %\n",
            model.id(),
            all_sum / all_n,
            100.0 * all_max as f64 / budget as f64,
            100.0 * busy_sum as f64 / busy_n as f64 / budget as f64,
            100.0 * busy_max as f64 / budget as f64
        );
        eprint!("{line}");
        report += &line;
    }
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("frame-budget.txt"), report).unwrap();
}

/// On the 48K the sprites race the beam. Erasing and drawing both sweep
/// a sprite's lines top to bottom faster than the beam (about 150 T a line
/// against 224), so a sprite can only show torn if the beam reaches its
/// top line after its erase began and before its draw began. Count those.
#[test]
fn beam_race_on_the_48k() {
    let mut total_all = 0;
    let mut torn_all = 0;
    for level in [0u8, 1, 4] {
        let mut g = start(Model::Spectrum48k, level);
        g.poke("g_cheat", 8 | 4 | 2);
        g.run(100);
        let (erase, draw) = (sym("spr_erase"), sym("spr_draw"));
        g.m.set_breakpoints(&[erase, draw]);
        let mut first_t = std::collections::HashMap::new();
        let (mut total, mut torn) = (0u32, 0u32);
        let mut frames = 0;
        while frames < 500 {
            let st = g.m.run_frame();
            if !st.breakpoint {
                frames += 1;
                continue;
            }
            let ix = g.m.cpu().ix;
            let t = g.m.frame_tstate();
            if g.m.cpu().pc == erase {
                // its old top line (the record of screen 0)
                first_t.insert(ix, (t, g.m.peek(ix + 9) as u32));
            } else if let Some((t0, oy)) = first_t.remove(&ix) {
                let y = (g.m.peek(ix + 2) as u32).min(oy);
                let beam = 14336 + y * 224;
                total += 1;
                if t0 < beam && beam < t {
                    torn += 1;
                    if torn <= 3 {
                        eprintln!("  late: top line {y} erased from {t0}, drawn from {t}, beam there at {beam}");
                    }
                }
            }
        }
        g.m.set_breakpoints(&[]);
        eprintln!("garden {}: {torn} of {total} sprite redraws had the beam pass between erase and draw", level + 1);
        total_all += total;
        torn_all += torn;
    }
    let pct = 100.0 * torn_all as f64 / total_all.max(1) as f64;
    eprintln!("48K beam race: {torn_all} of {total_all} ({pct:.2} %)");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("beam-race.txt"), format!("{torn_all} of {total_all} sprite redraws ({pct:.2} %)\n")).unwrap();
    assert!(pct < 2.0, "too many sprites drawn under the beam");
}

/// A last look: gameplay on a few gardens with lit lanterns, for the README.
#[test]
fn screenshots() {
    for model in MODELS {
        let mut g = start(model, 2);
        g.poke("g_cheat", 8 | 4 | 1 | 2);
        g.run(700);
        g.shot("garden3");
        let mut g = start(model, 6);
        g.poke("g_cheat", 8 | 4 | 1 | 2);
        g.run(900);
        g.shot("garden7");
    }
    let m = Machine::new(Model::Spectrum48k);
    let _ = png(&m, 1);
}

/// Music: on the 128K the title plays zx-music's PT3 module through its
/// Z80 player and the game the kit's player (AY registers move); on the
/// 48K the title tune's lead plays on the beeper (speaker edges).
#[test]
fn music_plays() {
    let mut g = Game::boot(Model::Spectrum128k, out(), "glimmerwood.tap");
    let mut vols = std::collections::BTreeSet::new();
    let mut tones = std::collections::BTreeSet::new();
    for _ in 0..300 {
        g.run(1);
        let r = g.m.ay_registers().unwrap();
        vols.insert((r[8], r[9], r[10]));
        tones.insert(r[0] as u16 | (r[1] as u16) << 8);
    }
    assert!(vols.len() > 10 && tones.len() > 4, "128K title: AY registers {} volumes, {} tones", vols.len(), tones.len());
    assert_eq!(g.m.peek(sym("mus_xhook")), 0xC3, "the PT3 player is hooked in");
    let mut g = start(Model::Spectrum128k, 0);
    g.poke("g_cheat", 1);
    let (mut tones, mut lead) = (std::collections::BTreeSet::new(), 0);
    for _ in 0..800 {
        g.run(1);
        let r = g.m.ay_registers().unwrap();
        tones.insert((r[0], r[1], r[2], r[3]));
        if r[8] > 6 {
            lead += 1;
        }
    }
    assert!(tones.len() > 12 && lead > 100, "128K game music: {} tone settings, lead sounding {lead} frames", tones.len());
    // 48K: the beeper lead on the title
    let mut g = Game::boot(Model::Spectrum48k, out(), "glimmerwood.tap");
    g.m.set_sample_rate(48_000.0);
    let mut audio = Vec::new();
    let mut loud = 0;
    for _ in 0..200 {
        g.run(1);
        audio.clear();
        g.m.take_audio(&mut audio);
        let (lo, hi) = audio.iter().fold((f32::MAX, f32::MIN), |(a, b), &s| (a.min(s), b.max(s)));
        if hi - lo > 0.1 {
            loud += 1;
        }
    }
    assert!(loud > 100, "48K title: the beeper sounded in {loud} of 200 frames");
}

/// H pauses and resumes the game.
#[test]
fn pause_key() {
    let mut g = start(Model::Spectrum128k, 0);
    g.poke("g_cheat", 1);
    g.press(&[Key::H], 3);
    g.run(5);
    let (loops, x) = (g.word("g_dbg_loops"), g.m.peek(sym("ENT") + 1));
    g.m.key(Key::P, true);
    g.run(50);
    g.m.key(Key::P, false);
    assert_eq!(g.word("g_dbg_loops"), loops, "paused");
    assert_eq!(g.m.peek(sym("ENT") + 1), x, "Pip holds still while paused");
    assert_eq!(g.m.border(), 1);
    g.press(&[Key::H], 3);
    g.run(10);
    assert!(g.word("g_dbg_loops") > loops, "resumed");
    assert_eq!(g.word("g_dbg_over"), 0);
}
