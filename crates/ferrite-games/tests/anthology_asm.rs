//! Play the six assembly tapes through the Spectrum keyboard, including endings
//! and restart. The controllers read the same discrete positions shown on screen.
use ferrite_games::{Project, games_dir};
use zx::{Key, Machine, Model, Options};

const RIGHT: u8 = 1;
const LEFT: u8 = 2;
const DOWN: u8 = 4;
const UP: u8 = 8;
const FIRE: u8 = 16;

struct Play {
    m: Machine,
    frames: usize,
}

impl Play {
    fn new(name: &str, model: Model) -> Self {
        let project = Project::new(games_dir().join("anthology").join(name));
        let manifest = project.manifest().unwrap();
        let output = project.build(&manifest).unwrap().output;
        let tap = format!("{}.tap", manifest.name);
        let mut m = Machine::new(model);
        m.set_options(Options {
            tape_sound: false,
            ..Default::default()
        });
        m.load_file(&tap, output.file(&tap).unwrap()).unwrap();
        let prompt = output
            .symbols
            .iter()
            .find(|(s, _)| s == "game_loop")
            .unwrap()
            .1;
        m.set_breakpoints(&[prompt]);
        for _ in 0..4000 {
            if m.run_frame().breakpoint {
                break;
            }
        }
        assert_eq!(m.cpu().pc, prompt, "{tap} never reached its title");
        // The briefing starts at column one. An overlong line can wrap into
        // another row or overwrite its own left margin on the Spectrum.
        for line in &ferrite_games::harness::screen_text(&m)[5..21] {
            assert!(
                line.is_empty() || line.starts_with(' '),
                "{tap}: briefing overflow: {line}"
            );
        }
        m.set_breakpoints(&[]);
        let mut play = Self { m, frames: 0 };
        play.start();
        play
    }

    fn start(&mut self) {
        self.refresh(0, 4);
        self.refresh(FIRE, 4);
        self.refresh(0, 18);
        assert_eq!(self.state(), 1);
    }

    fn refresh(&mut self, keys: u8, count: usize) {
        for (i, k) in [Key::P, Key::O, Key::A, Key::Q, Key::Space]
            .into_iter()
            .enumerate()
        {
            self.m.key(k, keys & (1 << i) != 0);
        }
        for _ in 0..count {
            self.m.run_frame();
        }
        self.frames += count;
    }

    fn state(&self) -> u8 {
        self.m.peek(0x7000)
    }
    fn stage(&self) -> u8 {
        self.m.peek(0x7001)
    }
    fn time(&self) -> u8 {
        self.m.peek(0x7004)
    }
    fn held(&self) -> u8 {
        self.m.peek(0x7005)
    }
    fn data(&self, i: u16) -> u8 {
        self.m.peek(0x7100 + i)
    }

    // On both clock divisions sample the next simulation step. A newly won
    // stage paints its introduction and arena before accepting another input.
    fn step(&mut self, keys: u8) {
        let (old_tick, old_stage) = (self.time(), self.stage());
        for _ in 0..12 {
            self.refresh(keys, 1);
            if self.state() != 1 {
                return;
            }
            if self.stage() != old_stage {
                self.refresh(0, 18);
                return;
            }
            if self.time() != old_tick {
                return;
            }
        }
        panic!("stalled at PC {:04x}", self.m.cpu().pc);
    }

    fn edge(&self, key: u8) -> u8 {
        if self.held() & key == 0 { key } else { 0 }
    }

    fn walk(&mut self, control: fn(&Play) -> u8, limit: usize, ending: u8) {
        let before = self.frames;
        while self.state() == 1 && self.frames - before < limit {
            self.step(control(self));
        }
        assert_eq!(
            self.state(),
            ending,
            "frames {} stage {} points {} tick {} data {:?}",
            self.frames - before,
            self.stage(),
            self.m.peek(0x7003),
            self.time(),
            (0..18).map(|i| self.data(i)).collect::<Vec<_>>()
        );
        eprintln!("ending {ending} in {} display frames", self.frames - before);
        self.refresh(0, 20);
        self.start();
        assert_eq!((self.stage(), self.m.peek(0x7002)), (1, 3));
    }
}

fn carbon(p: &Play) -> u8 {
    let selected = p.data(5);
    let drum = p.data(0);
    let target = if selected & 1 == 0 {
        drum + 1
    } else {
        28 - drum
    };
    let genuine = p.stage() == 1 || selected != p.data(12);
    if genuine && p.data(1 + selected as u16).abs_diff(target) <= 1 {
        return p.edge(FIRE);
    }
    // The even strips normally run parallel to the first drum. Dry them
    // to change the phase, or select the opposite-running second plate.
    if !genuine || selected & 1 == 0 {
        return p.edge(RIGHT);
    }
    if p.stage() == 3 && p.data(6 + selected as u16) == 0 {
        p.edge(UP)
    } else {
        0
    }
}
fn knots(p: &Play) -> u8 {
    let hook = 3 + (p.data(0) + 1) * 6;
    if p.data(1).abs_diff(hook) <= 1 {
        p.edge(FIRE)
    } else {
        RIGHT
    }
}
fn foundry(p: &Play) -> u8 {
    let jet = if p.data(0) < 16 {
        3
    } else if p.data(1) > 7 {
        2
    } else {
        let d = p.data(3).wrapping_sub(p.data(4)) & 15;
        return if d == 0 || (d <= 1 && p.time().wrapping_add(1) & 3 != 0) {
            p.edge(FIRE)
        } else {
            0
        };
    };
    if p.data(2) == jet {
        p.edge(UP)
    } else {
        p.edge(RIGHT)
    }
}
fn scull(p: &Play) -> u8 {
    let stroke = if p.data(3) == RIGHT { LEFT } else { RIGHT };
    let gate = p.data(2);
    let rival_lane = p.data(7);
    let approaching = ((5..=7).contains(&p.data(6)) && rival_lane == gate)
        || ((26..=28).contains(&p.data(6)) && (rival_lane + 1) % 3 == gate);
    let target = if approaching { (gate + 1) % 3 } else { gate };
    let lane = match p.data(0).cmp(&target) {
        std::cmp::Ordering::Greater => p.edge(UP),
        std::cmp::Ordering::Less => p.edge(DOWN),
        std::cmp::Ordering::Equal => 0,
    };
    if p.data(1) <= 8 && (target != gate || p.data(0) != gate) {
        lane
    } else {
        stroke | lane
    }
}
fn observe(p: &Play) -> u8 {
    if p.data(0) != p.data(2) {
        return p.edge(RIGHT);
    }
    if p.data(1) != p.data(3) {
        return p.edge(UP);
    }
    if p.time().wrapping_add(1) & 31 < 8 {
        p.edge(FIRE)
    } else {
        0
    }
}
fn relay(p: &Play) -> u8 {
    let order = [[0, 1, 2, 3, 4, 5], [1, 0, 5, 4, 3, 2], [2, 1, 0, 3, 5, 4]];
    let i = order[(p.stage() - 1) as usize][p.data(4) as usize];
    let x = [5, 9, 20, 26, 21, 6][i];
    let y = [9, 3, 2, 6, 11, 12][i];
    let (px, py) = (p.data(0), p.data(1));
    // Always face east on reaching a stake, on both legs.
    if py < y {
        DOWN
    } else if py > y {
        UP
    } else if px > x || (px == x && p.data(2) != 0) {
        LEFT
    } else if px < x {
        RIGHT
    } else {
        p.edge(FIRE)
    }
}
fn mistime(p: &Play) -> u8 {
    p.edge(FIRE)
}
fn wrong_lane(p: &Play) -> u8 {
    let stroke = if p.data(3) == RIGHT { LEFT } else { RIGHT };
    stroke | if p.data(0) != 0 { p.edge(UP) } else { 0 }
}

#[test]
fn carbon_tape() {
    let mut p = Play::new("the-carbon-exchange", Model::Spectrum48k);
    p.step(UP | DOWN);
    assert_eq!(p.data(11), 0);
    assert!(p.data(6) > 0);
    p.walk(carbon, 2000, 2);
    p.walk(mistime, 300, 3);
}
#[test]
fn knots_tape() {
    let mut p = Play::new("canvas-of-knots", Model::Spectrum48k);
    p.walk(knots, 1500, 2);
    p.walk(mistime, 300, 3);
}
#[test]
fn foundry_tape() {
    let mut p = Play::new("pinwheel-foundry", Model::Spectrum48k);
    p.walk(foundry, 1200, 2);
    p.walk(mistime, 300, 3);
}
#[test]
fn scull_tape() {
    let mut p = Play::new("scullers-wake", Model::Spectrum128k);
    p.walk(scull, 6000, 2);
    p.walk(wrong_lane, 600, 3);
}
#[test]
fn observatory_tape() {
    let mut p = Play::new("half-light-observatory", Model::Spectrum48k);
    p.walk(observe, 800, 2);
    p.walk(mistime, 300, 3);
}
#[test]
fn relay_tape() {
    let mut p = Play::new("relay-at-red-tarn", Model::Spectrum128k);
    p.walk(relay, 5000, 2);
    p.walk(|_| 0, 12000, 3);
}

// T-state at which the ULA reads an eight-pixel group, matching Ferrite's
// beam renderer and the 48K sprite gate. Each cell is eight pairs of pixel
// and colour bytes. A split can appear even if every byte individually has
// either its original or its final value.
fn screen_sample(m: &Machine) -> Vec<u8> {
    (0x4000..0x5b00).map(|a| m.peek(a)).collect()
}
fn fetch_scan(name: &str, model: Model, div: usize, controller: fn(&Play) -> u8, edition: u8) {
    let mut p = Play::new(name, model);
    for _ in 0..5000 {
        if p.stage() == edition && (edition == 1 || name != "relay-at-red-tarn" || p.data(3) == 1) {
            break;
        }
        p.step(controller(&p));
        assert_eq!(p.state(), 1);
    }
    assert_eq!(p.stage(), edition);
    if edition == 3 && name == "relay-at-red-tarn" {
        assert_eq!(p.data(3), 1);
    }
    // Whole-machine screen in the final edition, useful when qualifying an
    // editable source change. Produces no files in an ordinary test run.
    if edition == 3
        && let Some(path) = std::env::var_os("FERRITE_ANTHOLOGY_SHOTS")
    {
        let (w, h) = p.m.framebuffer_size();
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for &c in p.m.framebuffer() {
            ppm.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
        }
        std::fs::write(std::path::Path::new(&path).join(format!("{name}.ppm")), ppm).unwrap();
    }
    let base = p.m.physical_address(0x4000).unwrap();
    let mut watch: Vec<_> = (0..6912).map(|o| base + o).collect();
    // A full page plus the guard below it captures the stack high-water
    // mark without replacing game memory with sentinel bytes.
    watch.extend((0xbc00..0xbdf0).map(|a| p.m.physical_address(a).unwrap()));
    let mut lowest_stack = 0xbdf0u16;
    p.m.set_write_watch(&watch);
    let (first, line_t) = if model == Model::Spectrum48k {
        (14336, 224)
    } else {
        (14362, 228)
    };
    let mut old = screen_sample(&p.m);
    let (mut changed, mut splits, mut updates) = (0, 0, 0);
    let (mut earliest, mut latest) = (u32::MAX, 0);
    let mut by_cell = [0u32; 768];
    let mut late_frames = 0;
    for f in 0..1500 {
        let tick = p.time();
        let keys = match name {
            "the-carbon-exchange" if f < 300 && p.m.peek(0x7003) < 2 => carbon(&p),
            "the-carbon-exchange" => {
                if f % 67 == 0 {
                    RIGHT | UP
                } else if f == 111 {
                    DOWN
                } else {
                    0
                }
            }
            "pinwheel-foundry" => {
                if f % 5 == 0 {
                    RIGHT | UP
                } else {
                    0
                }
            }
            "half-light-observatory" => {
                if f % 7 == 0 {
                    RIGHT | UP
                } else {
                    0
                }
            }
            "scullers-wake" => {
                let racing = scull(&p);
                (racing & (UP | DOWN))
                    | if f % 40 < 2 {
                        racing & (LEFT | RIGHT)
                    } else {
                        0
                    }
            }
            "canvas-of-knots" => {
                // Watch the low kite crossing the leading sack before pulling.
                let bird = if p.data(3) <= 1 { 29 } else { p.data(3) - 1 };
                let position = p.data(1) + 1;
                let load = (6i16 - position as i16).clamp(1, 30) as u8;
                if f % 60 < 6 && (bird + 19) & 31 != load + 1 && (position < 6 || position != bird)
                {
                    RIGHT
                } else {
                    0
                }
            }
            _ => {
                if f % 80 < 40 {
                    RIGHT
                } else {
                    LEFT
                }
            }
        };
        p.refresh(keys, 1);
        updates += usize::from(p.time() != tick);
        let mut hits = p.m.take_write_hits();
        hits.retain(|h| {
            if (0xbc00..0xbdf0).contains(&h.addr) {
                lowest_stack = lowest_stack.min(h.addr);
                false
            } else {
                true
            }
        });
        let mut new = old.clone();
        let mut mixed = [0u8; 768]; // bit 0 saw old, bit 1 saw new
        for h in &hits {
            new[(h.phys - base) as usize] = h.new;
        }
        for h in &hits {
            let o = (h.phys - base) as usize;
            if old[o] == new[o] {
                assert_eq!(h.new, old[o], "transient screen byte {o:#x}");
                continue;
            }
            // The compositor writes a final pixel or colour byte once.
            assert_eq!((h.old, h.new), (old[o], new[o]));
            changed += 1;
            let col = o % 32;
            let (start, n) = if o < 6144 {
                (((o >> 8) & 7) | ((o >> 2) & 56) | ((o >> 5) & 192), 1)
            } else {
                (((o - 6144) / 32) * 8, 8)
            };
            let cell = start / 8 * 32 + col;
            earliest = earliest.min(h.t);
            latest = latest.max(h.t);
            for y in start..start + n {
                let t = first + y as u32 * line_t + 4 * col as u32;
                mixed[cell] |= if h.t <= t { 2 } else { 1 };
            }
        }
        late_frames += usize::from(mixed[5 * 32..19 * 32].iter().any(|v| v & 1 != 0));
        for (cell, &v) in mixed.iter().enumerate() {
            if v == 3 {
                splits += 1;
                by_cell[cell] += 1;
            }
        }
        assert_eq!(p.state(), 1, "{name} at frame {f}");
        assert_eq!(p.stage(), edition, "stage transition during trace");
        old = new;
    }
    let cells: Vec<_> = by_cell
        .iter()
        .enumerate()
        .filter(|(_, n)| **n != 0)
        .map(|(i, n)| (i % 32, i / 32, *n))
        .collect();
    eprintln!(
        "{name} {model:?} edition {edition}: 1500 frames, {updates} updates, {changed} changed screen bytes, {splits} split cells, {late_frames} late playfields, writes {earliest}..{latest} T; lowest stack {lowest_stack:#06x}; {cells:?}"
    );
    assert!(
        (0xbd00..0xbdf0).contains(&lowest_stack),
        "stack guard/high-water"
    );
    assert!(changed > 100 && updates == 1500 / div);
    assert_eq!(splits, 0, "{name} split cells");
    assert_eq!(late_frames, 0, "{name} late playfields");
}

#[test]
fn representative_and_final_editions_display() {
    for (name, model, div, control) in [
        (
            "the-carbon-exchange",
            Model::Spectrum48k,
            1,
            carbon as fn(&Play) -> u8,
        ),
        ("pinwheel-foundry", Model::Spectrum48k, 1, foundry),
        ("canvas-of-knots", Model::Spectrum48k, 2, knots),
        ("half-light-observatory", Model::Spectrum48k, 2, observe),
        ("scullers-wake", Model::Spectrum128k, 2, scull),
        ("relay-at-red-tarn", Model::Spectrum128k, 2, relay),
    ] {
        fetch_scan(name, model, div, control, 1);
        fetch_scan(name, model, div, control, 3);
    }
}
