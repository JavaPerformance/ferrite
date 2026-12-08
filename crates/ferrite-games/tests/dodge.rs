//! Dodge (games/dodge), the small BASIC game of milestone M2, compiled by
//! zxc: it builds into a tape, loads and shows its title on the 48K and
//! 128K; left alone, a rock lands on the player and the game ends with the
//! score kept as the best; an autopilot reading the rocks from memory
//! moves the player with O and P and keeps scoring; the main loop keeps to
//! the 50 Hz frame.

use ferrite_games::harness::{screen_text, Game};
use ferrite_games::project::Project;
use zx::{Key, Machine, Model};

const FLOOR: u8 = 21;
const TOP: u8 = 2;
const ROCKS: u16 = 6;

fn build() -> zx_pack::BuildOutput {
    let p = Project::new(ferrite_games::games_dir().join("dodge"));
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    assert!(b.gaps.is_empty(), "compiled by zxc throughout: {:?}", b.gaps);
    assert!(b.build.warnings.is_empty(), "{:?}", b.build.warnings);
    b.output
}

fn text(g: &Game) -> String {
    screen_text(&g.m).join("\n")
}

/// Load the tape and run until the title is up.
fn boot(out: &zx_pack::BuildOutput, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file("dodge.tap", out.file("dodge.tap").expect("dodge.tap")).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    for _ in 0..4000 {
        g.m.run_frame();
        if text(&g).contains("D O D G E") {
            g.run(5);
            return g;
        }
    }
    panic!("{model:?}: no title\n{}", text(&g));
}

/// Start a game from the title (any key).
fn start(g: &mut Game) {
    g.press(&[Key::Space], 3);
    g.run(3);
    assert!(text(g).starts_with("SCORE 0"), "{}", text(g));
    assert_eq!(g.peek("_alive"), 1);
}

fn rocks(g: &Game) -> Vec<(u8, u8)> {
    let (x, y) = (g.sym("_rockX"), g.sym("_rockY"));
    (0..ROCKS).map(|i| (g.m.peek(x + i), g.m.peek(y + i))).collect()
}

/// Run until the game is over (at most `frames`); the frames it took.
fn until_over(g: &mut Game, frames: usize, mut each: impl FnMut(&mut Game)) -> Option<usize> {
    for n in 0..frames {
        each(g);
        g.m.run_frame();
        if g.peek("_alive") == 0 {
            return Some(n);
        }
    }
    None
}

#[test]
fn builds_and_plays_on_48k_and_128k() {
    let out = build();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut g = boot(&out, model);
        let t = text(&g);
        assert!(t.contains("O and P: left and right") && t.contains("press a key to start"), "{t}");
        start(&mut g);
        // Left alone, a rock lands on the player.
        let n = until_over(&mut g, 30_000, |_| {}).unwrap_or_else(|| panic!("{model:?}: still alive\n{}", text(&g)));
        g.run(10);
        let score = g.word("_score");
        let t = text(&g);
        assert!(t.contains("GAME OVER"), "{model:?}\n{t}");
        assert!(t.starts_with(&format!("SCORE {score}")), "{model:?}\n{t}");
        assert_eq!((g.word("_best"), g.word("_games")), (score, 1), "{model:?}");
        assert!(score > 0 && n > 100, "{model:?}: score {score} after {n} frames");
        // Back to the title, with the best score.
        g.run(60);
        let t = text(&g);
        assert!(t.contains("D O D G E") && t.contains(&format!("best score {score}")), "{model:?}\n{t}");
    }
}

/// Keys from the rocks: move away from a column a rock is about to land
/// in, towards the nearest safe one.
fn autopilot(g: &mut Game) {
    let px = g.peek("_playerX");
    let danger = |c: u8, r: &[(u8, u8)]| r.iter().any(|&(x, y)| x == c && (TOP..=FLOOR).contains(&y) && y + 5 >= FLOOR);
    let r = rocks(g);
    let mut keys = (false, false);
    if danger(px, &r) {
        let safe = |c: i16| (0..32).contains(&c) && !danger(c as u8, &r);
        let left = (1..32).find(|d| safe(px as i16 - d));
        let right = (1..32).find(|d| safe(px as i16 + d));
        match (left, right) {
            (Some(l), Some(rt)) if l < rt => keys.0 = true,
            (Some(_), None) => keys.0 = true,
            (_, Some(_)) => keys.1 = true,
            _ => {}
        }
    }
    g.m.key(Key::O, keys.0);
    g.m.key(Key::P, keys.1);
}

#[test]
fn autopilot_keeps_scoring_at_50hz() {
    let out = build();
    let mut g = boot(&out, Model::Spectrum48k);
    start(&mut g);
    let f0 = g.word("_frames");
    let frames = 3000;
    let over = until_over(&mut g, frames, autopilot);
    let score = g.word("_score");
    let ticks = g.word("_frames").wrapping_sub(f0) as usize;
    eprintln!("autopilot: score {score} in {frames} frames (over: {over:?}), {ticks} game frames");
    assert!(score >= 40, "autopilot score {score} (over after {over:?} frames)\n{}", text(&g));
    // One HALT per frame: the BEEPs of landing rocks cost a frame now and
    // then, nothing else does.
    let end = over.unwrap_or(frames);
    assert!(ticks * 10 >= end * 9 && ticks <= end + 1, "{ticks} game frames in {end}");
}

/// Work per frame while the autopilot plays: T-states from the frame
/// interrupt to the main loop's HALT (the ROM interrupt routine
/// included), min / mean / max over 300 frames, on 48K and 128K. Printed
/// for the compiler's records (milestone M3 measures it before and after
/// optimising); a frame with a landing rock's BEEP runs over.
#[test]
fn work_per_frame() {
    let out = build();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut g = boot(&out, model);
        start(&mut g);
        let len = g.m.model().frame_tstates() as u64;
        let mut costs = Vec::new();
        for _ in 0..300 {
            if g.peek("_alive") == 0 {
                break;
            }
            autopilot(&mut g);
            let t0 = g.m.frame_count() * len;
            loop {
                g.m.step_instruction();
                if g.m.cpu().halted {
                    break;
                }
            }
            costs.push(g.m.frame_count() * len + g.m.frame_tstate() as u64 - t0);
            g.m.run_frame();
        }
        assert!(costs.len() >= 100, "{model:?}: the game ended after {} frames", costs.len());
        costs.sort();
        let mean = costs.iter().sum::<u64>() / costs.len() as u64;
        let median = costs[costs.len() / 2];
        eprintln!(
            "{model:?}: dodge work per frame over {} frames (min/median/mean/max T): {} / {median} / {mean} / {}",
            costs.len(),
            costs[0],
            costs[costs.len() - 1]
        );
    }
}
