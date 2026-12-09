//! Public-input playthroughs of the seven BASIC anthology games. Every
//! observation reads the running machine; all play goes through Spectrum keys.
use ferrite_games::{harness, project::Project};
use std::path::Path;
use zx::{JoystickKind, Key, Machine, Model, Options};

const TITLES: [&str; 7] = [
    "wick-and-wicker",
    "chordsmiths-bench",
    "cuttings-at-noon",
    "threadbare-theatre",
    "parcel-of-seconds",
    "the-kiln-ledger",
    "an-acre-of-glass",
];

#[derive(Default)]
struct Timing {
    poll: u16,
    update: u16,
    returned: Option<u16>,
    poll_time: u64,
    maximum: u64,
    polls: u64,
    stack_low: u16,
    active_flag: Option<u16>,
    active_polls: u64,
    stage_addr: u16,
    last_active: Option<(u8, u64)>,
    active_gap: u64,
    sounding: bool,
    perf_frames: usize,
    raced_frames: usize,
    in_scene: bool,
    scene_frames: usize,
    scene_races: usize,
    deepest_interrupt: u16,
    pose_before: Vec<u32>,
    pose_after: Vec<u32>,
    mixed_poses: usize,
    main_sp_min: Option<u16>,
}

/// Both live figures are one coupled pose. Sample its complete pixel and
/// attribute colours, including the full one-cell travel of each figure.
fn theatre_pose(m: &Machine, fetched: bool) -> Vec<u32> {
    let mut pixels = Vec::with_capacity(24 * 10 * 8);
    for y in 96u16..120 {
        for col in (7u16..12).chain(19..24) {
            if fetched {
                let i = (48 + usize::from(y)) * zx::SCREEN_WIDTH + 48 + usize::from(col) * 8;
                pixels.extend_from_slice(&m.framebuffer()[i..i + 8]);
                continue;
            }
            let bits =
                m.peek(0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col);
            let attr = m.peek(0x5800 + (y / 8) * 32 + col);
            let brightness = usize::from((attr >> 3) & 8);
            for bit in (0..8).rev() {
                let colour = if bits & (1 << bit) != 0 {
                    attr & 7
                } else {
                    (attr >> 3) & 7
                };
                let [r, g, b] = zx_gfx::palette::PALETTE[brightness + usize::from(colour)];
                pixels.push(u32::from_be_bytes([255, r, g, b]));
            }
        }
    }
    pixels
}

struct Play {
    m: Machine,
    symbols: Vec<(String, u16)>,
    title: &'static str,
    timing: Timing,
}
impl Play {
    fn load(title: &'static str) -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../games/anthology")
            .join(title);
        let p = Project::new(dir);
        let manifest = p.manifest().unwrap();
        let out = p.build(&manifest).unwrap().output;
        let model = if title == TITLES[1] {
            Model::Spectrum128k
        } else {
            Model::Spectrum48k
        };
        let mut m = Machine::new(model);
        m.set_options(Options {
            tape_sound: false,
            ..Default::default()
        });
        let name = format!("{}.tap", manifest.name);
        m.load_file(&name, out.file(&name).unwrap()).unwrap();
        let mut game = Self {
            m,
            symbols: out.symbols,
            title,
            timing: Timing::default(),
        };
        let boot = game.addr("ink_poster");
        game.m.set_breakpoints(&[boot]);
        for _ in 0..3000 {
            if game.m.run_frame().breakpoint {
                break;
            }
        }
        assert_eq!(game.m.cpu().pc, boot, "{title} did not boot");
        game.m.set_breakpoints(&[]);
        game.frames(12);
        game.capture("title");
        if std::env::var_os("FERRITE_BASIC_PERF").is_some() {
            game.m.set_perf(Some(zx::PerfConfig::default()));
        }
        game.timing.poll = game
            .symbols
            .iter()
            .find(|(n, _)| n == "_readControls")
            .map(|(_, a)| *a)
            .unwrap_or_else(|| game.addr("read_input"));
        game.timing.update = game.addr("_tickGame");
        game.timing.stack_low = u16::MAX;
        game.timing.stage_addr = game.addr("_stage");
        game.timing.active_flag = match title {
            "wick-and-wicker" => Some(game.addr("_flying")),
            "chordsmiths-bench" => Some(game.addr("_playing")),
            "threadbare-theatre" => Some(game.addr("_requests")),
            _ => None,
        };
        game.m
            .set_breakpoints(&[game.timing.poll, game.timing.update]);
        game
    }
    fn addr(&self, name: &str) -> u16 {
        self.symbols
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .unwrap_or_else(|| panic!("{}: {name}", self.title))
            .1
    }
    fn var(&self, name: &str) -> u8 {
        self.m.peek(self.addr(&format!("_{name}")))
    }
    fn frames(&mut self, n: usize) {
        let target = self.m.frame_count() + n as u64;
        while self.m.frame_count() < target {
            if !self.m.run_frame().breakpoint {
                if self.m.perf_on() {
                    for f in self.m.take_perf_frames() {
                        let t = &mut self.timing;
                        t.perf_frames += 1;
                        t.raced_frames += usize::from(f.races > 0);
                        if t.in_scene {
                            t.scene_frames += 1;
                            t.scene_races += usize::from(f.races > 0);
                            if self.title == "threadbare-theatre" {
                                let fetched = theatre_pose(&self.m, true);
                                let blank = fetched.iter().all(|&px| px == 0xff000000);
                                let old = fetched == t.pose_before;
                                let new = fetched == t.pose_after;
                                let mixed = !old && !new;
                                if mixed {
                                    t.mixed_poses += 1;
                                }
                                if mixed || f.races > 0 {
                                    eprintln!(
                                        "THEATRE frame {} old {} new {} black {} mixed {} same-line {:?}",
                                        f.frame,
                                        old,
                                        new,
                                        blank,
                                        mixed,
                                        f.events
                                            .iter()
                                            .filter(|e| e.kind == zx::PerfKind::Race)
                                            .map(|e| (e.t, e.a, e.b))
                                            .collect::<Vec<_>>()
                                    );
                                }
                            }
                        }
                        t.in_scene = false;
                        if let Some(sp) = f.main_sp_min {
                            t.main_sp_min = Some(t.main_sp_min.map_or(sp, |prev| sp.min(prev)));
                        }
                        t.deepest_interrupt = t.deepest_interrupt.max(f.isr_depth);
                    }
                }
                continue;
            }
            let pc = self.m.cpu().pc;
            let now = self.m.frame_count() * u64::from(self.m.model().frame_tstates())
                + u64::from(self.m.frame_tstate());
            let timing = &mut self.timing;
            if pc == timing.poll {
                timing.poll_time = now;
            } else if pc == timing.update {
                if self.title == "threadbare-theatre" && self.m.perf_on() {
                    timing.pose_before = theatre_pose(&self.m, false);
                }
                if timing.active_flag.is_some_and(|a| self.m.peek(a) != 0) {
                    timing.in_scene = true;
                    let frame = self.m.frame_count();
                    let stage = self.m.peek(timing.stage_addr);
                    if let Some((previous_stage, previous)) =
                        timing.last_active.replace((stage, frame))
                        && previous_stage == stage
                    {
                        timing.active_gap = timing.active_gap.max(frame - previous);
                    }
                    timing.active_polls += 1;
                    if self.title == "chordsmiths-bench"
                        && self.m.ay_registers().is_some_and(|r| {
                            r[7] & 7 == 0
                                && r[8] > 0
                                && r[9] > 0
                                && r[10] > 0
                                && (r[0] != 0 || r[1] != 0)
                                && (r[2] != 0 || r[3] != 0)
                                && (r[4] != 0 || r[5] != 0)
                        })
                    {
                        timing.sounding = true;
                    }
                } else {
                    timing.last_active = None;
                }
                let ret = harness::word(&self.m, self.m.cpu().sp);
                if timing.returned != Some(ret) {
                    self.m.set_breakpoints(&[timing.poll, timing.update, ret]);
                    timing.returned = Some(ret);
                }
                timing.stack_low = timing.stack_low.min(self.m.cpu().sp);
            } else if Some(pc) == timing.returned {
                if self.title == "threadbare-theatre" && self.m.perf_on() {
                    timing.pose_after = theatre_pose(&self.m, false);
                }
                timing.maximum = timing.maximum.max(now - timing.poll_time);
                timing.polls += 1;
            }
        }
    }
    fn tap(&mut self, k: Key) {
        self.m.key(k, true);
        self.frames(10);
        self.m.key(k, false);
        self.frames(10);
    }
    fn taps(&mut self, k: Key, n: u8) {
        for _ in 0..n {
            self.tap(k);
        }
    }
    fn perf_summary(&self, workload: &str) {
        let t = &self.timing;
        if self.title == "threadbare-theatre" && self.m.perf_on() {
            eprintln!(
                "THEATRE {workload} mixed fetched puppet poses {} / {}",
                t.mixed_poses, t.scene_frames
            );
            assert_eq!(
                t.mixed_poses, 0,
                "the ULA fetched an incomplete puppet pose"
            );
        }
        if let Some(low) = t.main_sp_min {
            eprintln!(
                "PERF {} {}: {} frames, {} frames with same-line ULA writes, {} active-state frames, {} active-state same-line frames, min main SP {:04X}, max IRQ stack {} bytes",
                self.title,
                workload,
                t.perf_frames,
                t.raced_frames,
                t.scene_frames,
                t.scene_races,
                low,
                t.deepest_interrupt
            );
        }
    }
    fn capture(&self, suffix: &str) {
        if let Some(dir) = std::env::var_os("FERRITE_BASIC_SHOTS") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                Path::new(&dir).join(format!("{}-{suffix}.png", self.title)),
                harness::png(&self.m, 2),
            )
            .unwrap();
        }
    }
    fn check(&self, name: &str, n: u8) {
        assert_eq!(
            self.var(name),
            n,
            "{}: {name}, screen {:?}",
            self.title,
            harness::screen_text(&self.m)
        );
    }
}

fn solve(g: &mut Play, id: usize, s: u8) {
    use Key::*;
    match id {
        0 => {
            for col in 0..6 {
                if (col + s) % 2 == 1 {
                    g.tap(Space);
                }
                if col < 5 {
                    g.tap(P);
                }
            }
            g.tap(Q);
            g.frames(160);
        }
        1 => {
            for t in 0..=s {
                g.tap(A);
                if t < s {
                    g.tap(P);
                }
            }
            g.tap(Space);
            g.frames(58);
        }
        2 => {
            let mut col = 0;
            for lane in 0..3 {
                let gap = (lane * 3 + s) % 12;
                g.taps(P, (gap + 12 - col) % 12);
                col = gap;
                g.tap(Space);
                if s > 1 {
                    g.taps(P, 4);
                    col = (col + 4) % 12;
                    g.taps(Space, 2);
                }
                if lane < 2 {
                    g.tap(A);
                }
            }
        }
        3 => {
            for j in 0..4 {
                g.taps(Q, (j + s) % 4);
                if j < 3 {
                    g.tap(P);
                }
            }
            g.tap(Space);
        }
        4 => {
            // Use the eastern crossing via column two to avoid the third courier.
            g.taps(P, 2);
            g.taps(Q, 2);
            g.taps(P, 5);
            g.taps(Q, 3);
        }
        5 => {
            let mut heat = 0;
            for shelf in 0..4 {
                for slot in 0..3 {
                    if slot == 0 || s == 3 {
                        g.taps(Q, 2);
                    }
                    if slot < 2 {
                        g.tap(P);
                    }
                }
                let wanted = (shelf + s) % 4;
                g.taps(A, (wanted + 4 - heat) % 4);
                heat = wanted;
                g.tap(Space);
                if shelf < 3 {
                    g.tap(P);
                }
            }
        }
        6 => {
            g.tap(A);
            for x in 0..10 {
                if x == s || (s == 3 && x == 4) {
                    g.taps(Q, 2);
                }
                if s > 1 && x == 8 {
                    g.tap(Q);
                }
                if x < 9 {
                    g.tap(P);
                }
            }
            g.tap(Space);
        }
        _ => unreachable!(),
    }
}
fn scenario(id: usize) {
    use Key::*;
    let mut g = Play::load(TITLES[id]);
    g.tap(Space);
    g.frames(15);
    g.check("stage", 1);
    g.check("outcome", 0);
    g.capture("play");
    match id {
        0 => {
            g.tap(Q);
            g.frames(150);
        }
        1 => g.taps(Q, 11),
        2 => g.taps(Space, 14),
        4 => g.taps(O, 22),
        _ => g.taps(Space, 3),
    }
    g.check("outcome", 2);
    g.capture("loss");
    g.tap(Space);
    g.tap(Space);
    g.frames(20);
    g.check("outcome", 0);
    for stage in 1..=3 {
        g.check("stage", stage);
        solve(&mut g, id, stage);
        g.frames(18);
    }
    g.check("outcome", 1);
    g.capture("win");
    g.tap(Space);
    g.tap(K);
    g.frames(15);
    g.check("stage", 1);
    g.check("outcome", 0);
    g.check("controlMode", 1);
    g.m.joystick(JoystickKind::Kempston, 1);
    g.frames(10);
    g.check("held", 1);
    let frame = u64::from(g.m.model().frame_tstates());
    eprintln!(
        "{}: {} completed input/update calls, slowest {} T ({:.2} frames), lowest sampled update SP {:04X}",
        g.title,
        g.timing.polls,
        g.timing.maximum,
        g.timing.maximum as f64 / frame as f64,
        g.timing.stack_low
    );
    g.perf_summary("full-play");
    if id == 1 {
        assert!(
            g.timing.sounding,
            "three AY voices must sound during playback"
        );
    }
    // A final ULA fetch may trail the last screen write by up to one frame.
    let budget = [4, 4, 5, 4, 5, 8, 6][id];
    assert!(
        g.timing.maximum + frame <= budget * frame,
        "{} missed its full board budget",
        g.title
    );
}

#[test]
fn wick_and_wicker() {
    scenario(0)
}
#[test]
fn chordsmiths_bench() {
    scenario(1)
}
#[test]
fn cuttings_at_noon() {
    scenario(2)
}
#[test]
fn threadbare_theatre() {
    scenario(3)
}
#[test]
fn parcel_of_seconds() {
    scenario(4)
}
#[test]
fn the_kiln_ledger() {
    scenario(5)
}
#[test]
fn an_acre_of_glass() {
    scenario(6)
}

/// Two continuous 1,500-refresh workloads per real-time title. The first
/// solves successive commissions. The second changes an additional control
/// between bells, circulates the tooth selector, or pulls opposing strings.
#[test]
fn busy_basic_scenes() {
    use Key::*;
    for id in [0, 1, 3] {
        for stress in [false, true] {
            let mut g = Play::load(TITLES[id]);
            g.tap(Space);
            g.frames(15);
            if id == 3 && stress {
                while g.timing.active_polls < 1500 {
                    for key in [Q, P, A, O] {
                        g.tap(key);
                    }
                }
            } else {
                while g.timing.active_polls < 1500 {
                    for s in 1..=3 {
                        g.check("stage", s);
                        if id == 0 && stress {
                            for col in 0..6 {
                                if (col + s) % 2 == 1 {
                                    g.tap(Space);
                                }
                                if col < 5 {
                                    g.tap(P);
                                }
                            }
                            g.m.key(Q, true);
                            g.frames(1);
                            g.m.key(Q, false);
                            for key in [O, P, O, P] {
                                g.tap(key);
                            }
                            g.frames(34);
                        } else {
                            if id == 1 && stress {
                                g.taps(P, 8);
                            }
                            solve(&mut g, id, s);
                            g.frames(12);
                        }
                    }
                    g.check("outcome", 1);
                    g.tap(Space);
                    g.tap(Space);
                    g.frames(15);
                }
            }
            let length = u64::from(g.m.model().frame_tstates());
            eprintln!(
                "{} {}: {} active polls, {} T worst read/update, {} frames maximum consecutive active poll interval",
                g.title,
                if stress { "stress" } else { "representative" },
                g.timing.active_polls,
                g.timing.maximum,
                g.timing.active_gap
            );
            g.perf_summary(if stress { "stress" } else { "representative" });
            assert!(g.timing.maximum < length * 3);
            assert_eq!(
                g.timing.active_gap, 1,
                "{} must make every active frame poll; four polls drive each scene update",
                g.title
            );
            if id == 1 {
                assert!(g.timing.sounding);
            }
        }
    }
}
