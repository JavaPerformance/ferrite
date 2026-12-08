//! Helpers for running games in `zx::Machine` from tests.

use zx::Machine;

/// Text on the screen read with the ROM font ('?' for other cells).
pub fn screen_text(m: &Machine) -> Vec<String> {
    let rom: Vec<u8> = (0x3D00..0x4000u16).map(|a| m.peek(a)).collect();
    (0..24u16)
        .map(|row| {
            let mut s = String::new();
            for col in 0..32u16 {
                let mut cell = [0u8; 8];
                for (i, b) in cell.iter_mut().enumerate() {
                    let y = row * 8 + i as u16;
                    *b = m.peek(0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col);
                }
                let found = (0..96).find(|&c| {
                    let g = &rom[c * 8..c * 8 + 8];
                    g == cell || g.iter().zip(cell.iter()).all(|(a, b)| *a == !*b)
                });
                s.push(match found {
                    Some(c) => (b' ' + c as u8) as char,
                    None => '?',
                });
            }
            s.trim_end().to_string()
        })
        .collect()
}

pub fn word(m: &Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8
}

/// The picture as a PNG (352x296 framebuffer, scaled).
pub fn png(m: &Machine, scale: usize) -> Vec<u8> {
    let (w, h) = m.framebuffer_size();
    zx_gfx::Image::from_argb(w, h, m.framebuffer()).scaled(scale).encode_png()
}

/// Profile `frames` frames: T-states per frame spent in each routine
/// (global label), sorted by cost.
pub fn profile(m: &mut Machine, symbols: &[(String, u16)], frames: usize) -> Vec<(String, f64)> {
    m.set_profiling(true);
    m.reset_profile();
    for _ in 0..frames {
        m.run_frame();
    }
    let prof = m.profile().unwrap().to_vec();
    m.set_profiling(false);
    let mut globals: Vec<(u16, &str)> = symbols
        .iter()
        .filter(|(n, _)| !n.contains('.') && n.chars().next().is_some_and(|c| c.is_ascii_lowercase()))
        .map(|(n, a)| (*a, n.as_str()))
        .collect();
    globals.sort();
    let mut acc: std::collections::HashMap<String, u64> = Default::default();
    for (pc, &t) in prof.iter().enumerate() {
        if t == 0 {
            continue;
        }
        let name = match globals.partition_point(|(a, _)| *a as usize <= pc) {
            0 => "?".to_string(),
            i if pc < 0x4000 => format!("ROM{}", if i > 0 { "" } else { "" }),
            i => globals[i - 1].1.to_string(),
        };
        *acc.entry(name).or_default() += t as u64;
    }
    let mut v: Vec<(String, f64)> = acc.into_iter().map(|(n, t)| (n, t as f64 / frames as f64)).collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    v
}

/// A game running in an emulated Spectrum, with its symbols.
pub struct Game {
    pub m: Machine,
    pub symbols: Vec<(String, u16)>,
    pub model: zx::Model,
}

/// Where tests write screenshots and reports: `$FERRITE_SHOTS`, else the
/// session scratchpad this was developed in.
pub const SHOTS_DEFAULT: &str = "/tmp/claude-0/-root-thingy/85e16ab9-85cc-4a68-a00d-4fb242db2caf/scratchpad/showcase";

pub fn shots_dir() -> std::path::PathBuf {
    std::env::var_os("FERRITE_SHOTS").map(Into::into).unwrap_or_else(|| SHOTS_DEFAULT.into())
}

impl Game {
    /// Load a tape (fast load) and run until the title scene is up.
    pub fn boot(model: zx::Model, out: &zx_pack::BuildOutput, file: &str) -> Game {
        let mut m = Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file(file, out.file(file).unwrap_or_else(|| panic!("no {file}"))).unwrap();
        let mut g = Game { m, symbols: out.symbols.clone(), model };
        let title = g.sym("title_scene.loop");
        g.m.set_breakpoints(&[title]);
        for _ in 0..4000 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        g.m.set_breakpoints(&[]);
        assert_eq!(g.m.cpu().pc, title, "{model:?}: title not reached, pc {:04X}", g.m.cpu().pc);
        g.m.run_frame();
        g
    }

    pub fn sym(&self, name: &str) -> u16 {
        self.symbols.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no symbol {name}")).1
    }
    pub fn peek(&self, name: &str) -> u8 {
        self.m.peek(self.sym(name))
    }
    pub fn word(&self, name: &str) -> u16 {
        word(&self.m, self.sym(name))
    }
    pub fn poke(&mut self, name: &str, v: u8) {
        let a = self.sym(name);
        self.m.poke(a, v);
    }
    pub fn run(&mut self, frames: usize) {
        for _ in 0..frames {
            self.m.run_frame();
        }
    }
    /// Hold keys for `frames` frames, then release them.
    pub fn press(&mut self, keys: &[zx::Key], frames: usize) {
        for &k in keys {
            self.m.key(k, true);
        }
        self.run(frames);
        for &k in keys {
            self.m.key(k, false);
        }
    }
    pub fn shot(&self, name: &str) {
        let dir = shots_dir();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}-{}.png", self.model.id())), png(&self.m, 2)).unwrap();
    }
    pub fn where_(&self) -> String {
        crate::project::symbolize(&self.symbols, self.m.cpu().pc)
    }
    /// The 3-byte BCD score as a number.
    pub fn score(&self) -> u32 {
        let a = self.sym("g_score");
        (0..3).fold(0, |acc, i| {
            let b = self.m.peek(a + i);
            acc * 100 + (b >> 4) as u32 * 10 + (b & 15) as u32
        })
    }
}

/// Work per game-loop iteration, in T-states: from the return of
/// `frame_sync` (label `after`) to the next call of the loop (`top`).
/// Runs `frames` frames; returns the iteration costs.
pub fn loop_costs(g: &mut Game, top: &str, after: &str, frames: usize) -> Vec<u32> {
    let (top, after) = (g.sym(top), g.sym(after));
    let frame_len = g.model.frame_tstates() as u64;
    g.m.set_breakpoints(&[top, after]);
    let mut costs = Vec::new();
    let mut start: Option<u64> = None;
    let mut n = 0;
    while n < frames {
        let st = g.m.run_frame();
        if !st.breakpoint {
            n += 1;
            continue;
        }
        let now = g.m.frame_count() * frame_len + g.m.frame_tstate() as u64;
        let pc = g.m.cpu().pc;
        if pc == after {
            start = Some(now);
        } else if pc == top {
            if let Some(s) = start.take() {
                costs.push((now - s) as u32);
            }
        }
    }
    g.m.set_breakpoints(&[]);
    costs
}
