//! Kit, the game framework (games/kit: scene, ui, hiscore, replay,
//! save, front, input2): the routines on the flat Z80 against Rust
//! models (ferrite_games::front_end's program), and on the emulated machines:
//! the Fuller joystick and the Kempston mouse, an Issue 2 keyboard, the
//! save round trips (tape, esxDOS on a DivMMC, TR-DOS on a Beta 128).
//! The demos' full loops and replays: tests/front_end_demos.rs.

use ferrite_games::kit_support::{self, Cpu, Rng};
use ferrite_games::front_end;

fn cpu() -> Cpu {
    front_end::cpu("", "start: ret\n")
}

fn kv(c: &Cpu, off: u16) -> u16 {
    c.sym("KIT_VARS") + off
}

/// The `;@ cost` lines of Kit's files.
fn costs() -> zx_assets::cost::KitCosts {
    let read = |f: &str| std::fs::read_to_string(ferrite_games::games_dir().join("kit").join(f)).unwrap();
    let srcs: Vec<(&str, String)> = front_end::FRONT_END_MODULES.iter().map(|f| (*f, read(f))).collect();
    let refs: Vec<(&str, &str)> = srcs.iter().map(|(f, s)| (*f, s.as_str())).collect();
    zx_assets::cost::KitCosts::from_sources(&refs)
}

/// Measured calls against the cost lines: (name, T-states, per-count).
struct Costs {
    kit: zx_assets::cost::KitCosts,
    bad: Vec<String>,
    seen: std::collections::BTreeMap<String, (u64, u64)>,
}

impl Costs {
    fn new() -> Costs {
        Costs { kit: costs(), bad: Vec::new(), seen: Default::default() }
    }
    fn check(&mut self, name: &str, t: u64, count: u64) {
        self.check_n(name, t, &[("", count)]);
    }
    /// Counts by item name (`per char`); a "" entry counts the others.
    fn check_n(&mut self, name: &str, t: u64, counts: &[(&str, u64)]) {
        let (c, _) = self.kit.get(name).unwrap_or_else(|| panic!("{name}: no cost line"));
        let count = |item: &str| {
            counts.iter().find(|(n, _)| *n == item).or_else(|| counts.iter().find(|(n, _)| n.is_empty())).map_or(1, |&(_, k)| k)
        };
        let (lo, hi) = c.bounds(&count);
        if (t as f64) < lo || (t as f64) > hi {
            self.bad.push(format!("{name}: {t} T, the contract says {lo}..{hi}"));
        }
        let e = self.seen.entry(name.to_string()).or_insert((u64::MAX, 0));
        *e = (e.0.min(t), e.1.max(t));
    }
    fn done(self) {
        for (n, (lo, hi)) in &self.seen {
            eprintln!("{n:<16} {lo:>7}..{hi:<7} T");
        }
        assert!(self.bad.is_empty(), "{} costs outside their lines:\n{}", self.bad.len(), self.bad.join("\n"));
    }
}

// ------------------------------------------------------------ hiscore

const HS_N: usize = 5;
const HS_BYTES: usize = 3;
const HS_NAME: usize = 3;
const HS_SIZE: usize = HS_BYTES + HS_NAME;

fn bcd(v: u32) -> [u8; HS_BYTES] {
    let d = format!("{:06}", v % 1_000_000);
    let b = d.as_bytes();
    [(b[0] - b'0') << 4 | (b[1] - b'0'), (b[2] - b'0') << 4 | (b[3] - b'0'), (b[4] - b'0') << 4 | (b[5] - b'0')]
}

/// hs_check against the model (the first entry with a lower score; an
/// equal one goes below), hs_insert (the rest move down, the last
/// drops out), over random tables and scores.
#[test]
fn hiscores_against_the_model() {
    let mut c = cpu();
    let mut costs = Costs::new();
    let tab = c.sym("HS_TAB");
    let defaults = 0xE000u16;
    let mut rng = Rng(5);
    for round in 0..300 {
        // A table, best first (some equal scores).
        let mut scores: Vec<u32> = (0..HS_N).map(|_| (rng.u16() as u32 % 50) * 100).collect();
        scores.sort_by(|a, b| b.cmp(a));
        let mut model: Vec<([u8; HS_BYTES], [u8; HS_NAME])> = scores.iter().enumerate().map(|(i, &s)| (bcd(s), [b'A' + i as u8; HS_NAME])).collect();
        for (i, (s, n)) in model.iter().enumerate() {
            let at = defaults as usize + i * HS_SIZE;
            c.bus.mem[at..at + HS_BYTES].copy_from_slice(s);
            c.bus.mem[at + HS_BYTES..at + HS_SIZE].copy_from_slice(n);
        }
        c.cpu.hl = defaults;
        let t = c.call_sym("hs_init");
        costs.check("hs_init", t, (HS_N * HS_SIZE) as u64);
        assert_eq!(c.peek(c.sym("hs_mark")), 0xFF);
        for _ in 0..4 {
            let v = (rng.u16() as u32 % 55) * 100;
            let s = bcd(v);
            let at = 0xE100u16;
            c.bus.mem[at as usize..at as usize + HS_BYTES].copy_from_slice(&s);
            c.cpu.hl = at;
            let t = c.call_sym("hs_check");
            costs.check("hs_check", t, 1);
            let want = model.iter().position(|(e, _)| e < &s).map_or(0xFF, |r| r as u8);
            assert_eq!(c.a(), want, "round {round}: hs_check({v}) on {:?}", model.iter().map(|m| m.0).collect::<Vec<_>>());
            let name = [b'X', b'Y', b'0' + (round % 10) as u8];
            c.bus.mem[0xE200..0xE200 + HS_NAME].copy_from_slice(&name);
            c.set_a(want);
            c.cpu.hl = at;
            c.cpu.de = 0xE200;
            let t = c.call_sym("hs_insert");
            if want != 0xFF {
                costs.check("hs_insert", t, ((HS_N - 1 - want as usize) * HS_SIZE) as u64);
                model.insert(want as usize, (s, name));
                model.truncate(HS_N);
                assert_eq!(c.peek(c.sym("hs_mark")), want);
            }
            for (i, (s, n)) in model.iter().enumerate() {
                let at = tab as usize + i * HS_SIZE;
                assert_eq!(&c.bus.mem[at..at + HS_BYTES], s, "round {round}: entry {i}'s score");
                assert_eq!(&c.bus.mem[at + HS_BYTES..at + HS_SIZE], n, "round {round}: entry {i}'s name");
            }
        }
        if round % 50 == 0 {
            hs_show_matches(&mut c, &model);
        }
    }
    costs.done();
}

/// hs_show prints "1 ABC 012345": each cell as print_glyph draws that
/// character (drawn again at row 23 for the comparison), the marked
/// entry in the mark's colour.
fn hs_show_matches(c: &mut Cpu, model: &[([u8; HS_BYTES], [u8; HS_NAME])]) {
    let cell = |c: &Cpu, col: u8, row: u8| -> (Vec<u8>, u8) {
        let r = row as usize;
        let pix = (0..8).map(|l| c.bus.mem[0x4000 + ((r & 0x18) << 8) + (l << 8) + ((r & 7) << 5) + col as usize]).collect();
        (pix, c.bus.mem[0x5800 + r * 32 + col as usize])
    };
    c.bus.mem[0x4000..0x5B00].fill(0);
    // A font: every character's lines its own (the glyph planes).
    let glyphs = c.sym("GLYPHS") as usize;
    for ch in 33..128usize {
        for l in 0..8 {
            c.bus.mem[glyphs + l * 256 + ch] = (ch as u8).rotate_left(l as u32) | 0x81;
        }
    }
    let scr_hi = c.sym("scr_hi");
    c.poke(scr_hi, 0x40);
    let mark = c.peek(c.sym("hs_mark"));
    c.cpu.bc = 4 << 8 | 2;
    c.cpu.de = 0x4647;
    c.call_sym("hs_show");
    for (i, (s, n)) in model.iter().enumerate() {
        let row = 2 + 2 * i as u8;
        let digits: Vec<u8> = s.iter().flat_map(|b| [b'0' + (b >> 4), b'0' + (b & 15)]).collect();
        let mut text = vec![b'1' + i as u8, b' '];
        text.extend_from_slice(n);
        text.push(b' ');
        text.extend_from_slice(&digits);
        for (k, &ch) in text.iter().enumerate() {
            let shown = cell(c, 4 + k as u8, row);
            c.set_a(ch);
            c.cpu.bc = (31 << 8) | 23;
            c.cpu.de = 0x47;
            if ch != b' ' {
                c.call_sym("print_glyph");
            } else {
                for l in 0..8 {
                    c.bus.mem[0x4000 + (2 << 11) + (l << 8) + (7 << 5) + 31] = 0;
                }
            }
            let want = cell(c, 31, 23);
            assert!(ch == b' ' || want.0.iter().any(|&p| p != 0), "print_glyph drew {:?}", ch as char);
            assert_eq!(shown.0, want.0, "hs_show: entry {i}, character {k} ({:?})", ch as char);
            if ch != b' ' {
                assert_eq!(shown.1, if i as u8 == mark { 0x46 } else { 0x47 }, "hs_show: entry {i}'s colour");
            }
        }
    }
}

// ------------------------------------------------------------- replay

/// One recorded update: the controls (in_now) and the elapsed frames.
fn byte(bits: u8, el: u8) -> u8 {
    bits & 0x1F | (el.clamp(1, 8) - 1) << 5
}

/// rec_start / rec_step record what rec_play / rec_step give back, update
/// by update: the controls (through in_force: the flat machine's ports
/// read nothing pressed), the elapsed frames (more than 8: 8), the
/// random seed; the format is runs (count, byte) ended by 0; a full
/// buffer stops the recording (REC_FULL) and plays back what it holds.
#[test]
fn replay_round_trip() {
    let mut c = cpu();
    let mut costs = Costs::new();
    let (buf, size) = (front_end::REC_BUF, front_end::REC_SIZE);
    let mut rng = Rng(11);
    for round in 0..20 {
        let n = 200 + (rng.u16() % 2000) as usize;
        // Controls held for runs of updates, elapsed mostly 1.
        let mut ups = Vec::new();
        while ups.len() < n {
            let bits = rng.u8() & 0x1F;
            let run = 1 + (rng.u16() % if round % 4 == 0 { 400 } else { 30 }) as usize;
            for _ in 0..run {
                let el = if rng.u8() < 230 { 1 } else { 1 + rng.u8() % 10 };
                ups.push((bits, el));
            }
        }
        ups.truncate(n);
        let seed = rng.u16();
        let rs = c.sym("rnd_seed") as usize;
        c.bus.mem[rs..rs + 2].copy_from_slice(&seed.to_le_bytes());
        let small = round == 3;
        c.poke(kv(&c, 74), 0); // in_mode: keys (the flat machine: none down)
        c.cpu.hl = buf;
        c.cpu.de = if small { 64 } else { size };
        let t = c.call_sym("rec_start");
        costs.check("rec_start", t, 1);
        assert_eq!(c.peek(c.sym("rec_state")), 1, "REC_RECORD");
        for &(bits, el) in &ups {
            c.poke(kv(&c, 77), bits); // in_force
            c.set_a(el);
            let t = c.call_sym("rec_step");
            costs.check("rec_step", t, 1);
            assert_eq!(c.a(), el, "recording gives the elapsed frames back");
            assert_eq!(c.peek(kv(&c, 75)), bits, "in_now");
        }
        c.poke(kv(&c, 77), 0);
        let state = c.peek(c.sym("rec_state"));
        // The format, against the model.
        let mut model: Vec<(u8, u8)> = Vec::new();
        for &(bits, el) in &ups {
            let b = byte(bits, el);
            match model.last_mut() {
                Some((n, v)) if *v == b && *n < 255 => *n += 1,
                _ => model.push((1, b)),
            }
        }
        let mut want = seed.to_le_bytes().to_vec();
        let room = if small { 64 } else { size as usize };
        let mut kept = 0;
        for &(n, b) in &model {
            if want.len() + 3 > room {
                break;
            }
            want.push(n);
            want.push(b);
            kept += n as usize;
        }
        want.push(0);
        assert_eq!(&c.bus.mem[buf as usize..buf as usize + want.len()], &want[..], "round {round}: the recording");
        assert_eq!(state, if kept < n { 4 } else { 1 }, "round {round}: REC_FULL only when it did not fit");
        c.call_sym("rec_stop");
        assert_eq!(c.peek(c.sym("rec_state")), 0);
        // Play it back: the same controls and elapsed frames, then REC_ENDED.
        c.bus.mem[rs..rs + 2].copy_from_slice(&[0x55, 0xAA]);
        c.poke(kv(&c, 74), 1); // in_mode: Kempston (back after the replay)
        c.cpu.hl = buf;
        let t = c.call_sym("rec_play");
        costs.check("rec_play", t, 1);
        assert_eq!(c.word(c.sym("rnd_seed")), seed, "the seed as recorded");
        assert_eq!(c.peek(kv(&c, 74)), 0, "keys while playing");
        for (i, &(bits, el)) in ups.iter().take(kept).enumerate() {
            c.set_a(1);
            let t = c.call_sym("rec_step");
            costs.check("rec_step", t, 1);
            assert_eq!(c.peek(c.sym("rec_state")), 2, "round {round}: update {i} plays");
            assert_eq!(c.a(), el.clamp(1, 8), "round {round}: update {i}'s elapsed frames");
            assert_eq!(c.peek(kv(&c, 75)), bits, "round {round}: update {i}'s controls");
        }
        c.set_a(1);
        c.call_sym("rec_step");
        assert_eq!(c.peek(c.sym("rec_state")), 3, "REC_ENDED after the last");
        assert_eq!(c.peek(kv(&c, 74)), 1, "in_mode back");
        assert_eq!(c.peek(kv(&c, 77)), 0, "in_force cleared");
        assert_eq!(c.word(c.sym("rec_count")) as usize, kept);
    }
    costs.done();
}

// -------------------------------------------------------------- scene

fn fade(a: u8) -> u8 {
    let ink = (a & 7).saturating_sub(1);
    let paper = ((a >> 3) & 7).saturating_sub(1);
    paper << 3 | ink
}

/// scn_init's fade table; scn_fade steps every attribute through it,
/// and 7 steps make any screen black; the cost lines.
#[test]
fn fade_steps_to_black() {
    let mut c = cpu();
    let mut costs = Costs::new();
    c.cpu.hl = 0xE000;
    let t = c.call_sym("scn_init");
    costs.check("scn_init", t, 1);
    let ft = c.sym("SCN_FADE");
    for a in 0..=255u8 {
        assert_eq!(c.peek(ft + a as u16), fade(a), "the table at {a:02X}");
    }
    let mut rng = Rng(3);
    let mut attrs: Vec<u8> = (0..768).map(|_| rng.u8()).collect();
    c.bus.mem[0x5800..0x5B00].copy_from_slice(&attrs);
    for step in 0..8 {
        let t = c.call_sym("scn_fade");
        costs.check_n("scn_fade", t, &[("back_screen", 0)]);
        attrs.iter_mut().for_each(|a| *a = fade(*a));
        assert_eq!(&c.bus.mem[0x5800..0x5B00], &attrs[..], "step {step}");
    }
    assert!(attrs.iter().all(|&a| a == 0));
    costs.done();
}

/// scn_wipe's columns: 4 columns cleared (pixels 0, attributes the
/// colour), the rest untouched, for each of the 8 steps.
#[test]
fn wipe_clears_four_columns_a_step() {
    let mut c = cpu();
    let mut costs = Costs::new();
    let mut rng = Rng(9);
    let screen: Vec<u8> = (0..6912).map(|_| rng.u8()).collect();
    c.bus.mem[0x4000..0x5B00].copy_from_slice(&screen);
    c.poke(c.sym("scn_colour"), 0x45);
    let mut want = screen.clone();
    for col in (0..32u8).step_by(4) {
        c.cpu.bc = col as u16;
        c.cpu.de = 0x4000;
        let t = c.call_sym("scn2_wipe");
        costs.check("scn2_wipe", t, 1);
        for y in 0..192usize {
            let base = (y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2;
            for x in col as usize..col as usize + 4 {
                want[base + x] = 0;
            }
        }
        for r in 0..24usize {
            for x in col as usize..col as usize + 4 {
                want[6144 + r * 32 + x] = 0x45;
            }
        }
        assert_eq!(&c.bus.mem[0x4000..0x5B00], &want[..], "columns {col}-{}", col + 3);
    }
    costs.done();
}

// ----------------------------------------------------------------- ui

/// A font for reading text back: glyph g's first line is g, the others
/// 0 (the cells' first pixel lines hold the characters printed).
fn font(c: &mut Cpu) {
    let g = c.sym("GLYPHS") as usize;
    for i in 0..256 {
        c.bus.mem[g + i] = i as u8;
        for l in 1..8 {
            c.bus.mem[g + l * 256 + i] = 0;
        }
    }
    c.poke(kv(c, 13), 0x40); // scr_hi
}

/// The characters printed on row `row`, columns `from..to`.
fn text(c: &Cpu, row: u8, from: u8, to: u8) -> String {
    (from..to)
        .map(|x| {
            let a = 0x4000 | (row as u16 & 0x18) << 8 | (row as u16 & 7) << 5 | x as u16;
            match c.peek(a) {
                0 => ' ',
                v => v as char,
            }
        })
        .collect()
}

fn attr(c: &Cpu, col: u8, row: u8) -> u8 {
    c.peek(0x5800 + row as u16 * 32 + col as u16)
}

/// ui_u16: five characters, right-aligned, spaces for leading zeros.
#[test]
fn u16_prints_right_aligned() {
    let mut c = cpu();
    font(&mut c);
    let mut costs = Costs::new();
    let mut rng = Rng(4);
    let mut vals: Vec<u16> = vec![0, 1, 9, 10, 99, 100, 1000, 9999, 10000, 65535, 40960];
    vals.extend((0..200).map(|_| rng.u16() >> (rng.u8() % 16)));
    for v in vals {
        c.cpu.hl = v;
        c.cpu.bc = 3 << 8 | 7;
        c.cpu.de = 0x47;
        let t = c.call_sym("ui_u16");
        costs.check("ui_u16", t, 1);
        assert_eq!(text(&c, 7, 3, 8), format!("{v:>5}"), "{v}");
        assert_eq!(c.cpu.bc >> 8, 8, "B: the column after it");
        assert!((3..8).all(|x| attr(&c, x, 7) == 0x47));
    }
    costs.done();
}

/// ui_centre clears its row and centres the text; ui_box draws a frame.
#[test]
fn centre_and_box() {
    let mut c = cpu();
    font(&mut c);
    let mut costs = Costs::new();
    for (i, s) in ["A", "HI-SCORES", "PRESS A KEY FOR EACH", "0123456789012345678901234567890"].iter().enumerate() {
        let at = 0xE000u16;
        c.bus.mem[at as usize..at as usize + s.len()].copy_from_slice(s.as_bytes());
        c.poke(at + s.len() as u16, 0);
        // something on the row first
        for x in 0..32 {
            c.poke(0x4000 + (5 & 7) * 32 + x, b'#');
        }
        c.cpu.hl = at;
        c.cpu.bc = 5;
        c.cpu.de = 0x0046;
        let t = c.call_sym("ui_centre");
        costs.check("ui_centre", t, s.len() as u64);
        let col = (32 - s.len()) / 2;
        let want = format!("{}{s}{}", " ".repeat(col), " ".repeat(32 - col - s.len()));
        assert_eq!(text(&c, 5, 0, 32), want, "text {i}");
        assert!((0..32).all(|x| attr(&c, x, 5) == 0x46));
    }
    // A box at column 3, row 10, 6 x 4.
    c.cpu.bc = 3 << 8 | 10;
    c.cpu.de = 6 << 8 | 4;
    c.set_a(0x0D);
    let t = c.call_sym("ui_box");
    costs.check_n("ui_box", t, &[("col", 6), ("row", 4), ("cell", 24)]);
    let pix = |x: u16, y: u16| {
        let a = 0x4000 | (y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2 | x / 8;
        c.peek(a) & (0x80 >> (x % 8)) != 0
    };
    for y in 80..112u16 {
        for x in 24..72u16 {
            let edge = y == 80 || y == 111 || x == 24 || x == 71;
            assert_eq!(pix(x, y), edge, "({x}, {y})");
        }
    }
    assert!((10..14).all(|r| (3..9).all(|x| attr(&c, x, r) == 0x0D)));
    costs.done();
}

/// ui_menu prints numbered items centred every 2 rows; ui_menu_step
/// moves with up and down (round the ends) and chooses with fire.
#[test]
fn menu_moves_and_chooses() {
    let mut c = cpu();
    font(&mut c);
    let mut costs = Costs::new();
    let items = b"START\0CONTROLS\0SCORES\0\0";
    c.bus.mem[0xE000..0xE000 + items.len()].copy_from_slice(items);
    c.cpu.hl = 0xE000;
    c.cpu.bc = 8;
    c.cpu.de = 0x4746;
    let t = c.call_sym("ui_menu");
    costs.check_n("ui_menu", t, &[("item", 3), ("char", 19)]);
    assert_eq!(text(&c, 8, 0, 32).trim(), "1 START");
    assert_eq!(text(&c, 10, 0, 32).trim(), "2 CONTROLS");
    assert_eq!(text(&c, 12, 0, 32).trim(), "3 SCORES");
    let sel = |c: &Cpu| (0..3).find(|i| attr(c, 0, 8 + 2 * i) == 0x47).map(|i| i as u8);
    assert_eq!(sel(&c), Some(0));
    let mut step = |c: &mut Cpu, new: u8| -> u8 {
        let k = kv(c, 76);
        c.poke(k, new);
        let t = c.call_sym("ui_menu_step");
        costs.check("ui_menu_step", t, 1);
        c.a()
    };
    assert_eq!(step(&mut c, 0), 0xFF);
    assert_eq!(step(&mut c, 4), 0xFF); // down
    assert_eq!(sel(&c), Some(1));
    assert_eq!(step(&mut c, 4), 0xFF);
    assert_eq!(step(&mut c, 4), 0xFF); // round to the top
    assert_eq!(sel(&c), Some(0));
    assert_eq!(step(&mut c, 8), 0xFF); // up: round to the bottom
    assert_eq!(sel(&c), Some(2));
    assert_eq!((0..3).filter(|i| attr(&c, 5, 8 + 2 * i) == 0x46).count(), 2);
    assert_eq!(step(&mut c, 16), 2); // fire
    costs.done();
}

/// in_name and ui_controls: the control methods round, by name.
#[test]
fn control_methods_by_name() {
    let mut c = cpu();
    let names = ["KEYBOARD", "KEMPSTON", "SINCLAIR 1", "SINCLAIR 2", "CURSOR", "FULLER", "MOUSE"];
    let read = |c: &Cpu, at: u16| {
        let mut s = String::new();
        let mut a = at;
        while c.peek(a) != 0 {
            s.push(c.peek(a) as char);
            a += 1;
        }
        s
    };
    for (m, n) in names.iter().enumerate() {
        c.set_a(m as u8);
        c.call_sym("in_name");
        assert_eq!(read(&c, c.cpu.hl), *n);
    }
    c.poke(kv(&c, 74), 0);
    for m in 1..=8u8 {
        c.call_sym("ui_controls");
        assert_eq!(c.peek(kv(&c, 74)), m % 7);
        assert_eq!(read(&c, c.cpu.hl), names[(m % 7) as usize]);
    }
}




// ----------------------------------------------------------- machines

/// A Kit program for the machines: kit_init, sav_init, then a HALT loop;
/// `sled` calls a routine (patched) and stops at `.wait`.
const MACHINE_CODE: &str = "
start:  di
        ld sp,STACK_TOP
        call kit_init
        call input_init
        call sav_init
main:   halt
        jr main
sled:   call 0
.wait:  jr .wait
t_name: db \"K5TEST\",0
t_none: db \"NOSUCH\",0
";

fn machine_program() -> z80_asm::Assembly {
    let mut a = kit_support::assemble(&front_end::front_end_program("", MACHINE_CODE));
    a.entry = a.symbol("start");
    a
}

/// After a sled call: carry, A, and the machine as the guard must leave
/// it (IM 2, I, interrupts on).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ret {
    carry: bool,
    a: u8,
}

/// Call `routine` through the sled with these registers (interrupts on),
/// run until it returns (at most `max` frames, holding `keys` from frame
/// `keys_at`); None if it did not return.
fn mcall(mc: &mut zx::Machine, a: &z80_asm::Assembly, routine: &str, r: [u16; 4], max: usize) -> Option<Ret> {
    let sled = a.symbol("sled").unwrap();
    let addr = a.symbol(routine).unwrap_or_else(|| panic!("no {routine}"));
    let main = a.symbol("main").unwrap();
    kit_support::run_to(mc, main, 10);
    mc.poke(sled + 1, addr as u8);
    mc.poke(sled + 2, (addr >> 8) as u8);
    {
        let c = mc.cpu_mut();
        (c.pc, c.af, c.hl, c.de, c.bc, c.iff1, c.iff2, c.halted) = (sled, r[0], r[1], r[2], r[3], true, true, false);
    }
    mc.set_breakpoints(&[sled + 3]);
    let mut done = false;
    for _ in 0..max {
        if mc.run_frame().breakpoint && mc.cpu().pc == sled + 3 {
            done = true;
            break;
        }
    }
    mc.set_breakpoints(&[]);
    if !done {
        return None;
    }
    let c = mc.cpu();
    let ret = Ret { carry: c.af & 1 != 0, a: (c.af >> 8) as u8 };
    // The guard's promises: interrupts on, IM 2 with the Kit's table,
    // the paging as the game had it (bank 0, ROM 1), the border.
    assert!(c.iff1, "{routine}: interrupts off after it");
    assert_eq!(c.im, 2, "{routine}: not IM 2 after it");
    assert_eq!(c.i, 0xBE, "{routine}: I");
    assert_eq!(mc.peek(a.symbol("bank_port").unwrap()), 0x10, "{routine}: bank_port");
    // Back to the HALT loop for the next call.
    mc.cpu_mut().pc = main;
    Some(ret)
}

const DATA: u16 = front_end::HS_TAB;

fn put_data(mc: &mut zx::Machine, seed: u8) -> Vec<u8> {
    let v: Vec<u8> = (0..30u8).map(|i| i.wrapping_mul(37) ^ seed).collect();
    for (i, b) in v.iter().enumerate() {
        mc.poke(DATA + i as u16, *b);
    }
    v
}

fn get_data(mc: &zx::Machine) -> Vec<u8> {
    (0..30).map(|i| mc.peek(DATA + i)).collect()
}

/// The block every medium holds: "FK", the version, the length, the
/// checksum (the data's bytes summed), 0, the data.
fn block(data: &[u8]) -> Vec<u8> {
    let sum: u16 = data.iter().map(|&b| b as u16).fold(0, u16::wrapping_add);
    let mut v = vec![b'F', b'K', 1, data.len() as u8, (data.len() >> 8) as u8, sum as u8, (sum >> 8) as u8, 0];
    v.extend_from_slice(data);
    v
}

/// sav_save / sav_load's registers: A = medium, HL = data, DE = size,
/// BC = name.
fn regs(a: &z80_asm::Assembly, medium: u8, size: u16, name: &str) -> [u16; 4] {
    [(medium as u16) << 8, DATA, size, a.symbol(name).unwrap()]
}

const SAV_TAPE: u8 = 0;
const SAV_ESX: u8 = 1;
const SAV_TRD: u8 = 2;

/// Boot a machine to BASIC (the system variables sav_init keeps), then
/// load the program from a tape made of it and run to `main`.
fn boot_tape(model: zx::Model, a: &z80_asm::Assembly, setup: impl FnOnce(&mut zx::Machine)) -> zx::Machine {
    let mut mc = zx::Machine::new(model);
    mc.set_options(zx::Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
    setup(&mut mc);
    mc.load_file("k5.tap", &a.to_tap("k5")).unwrap();
    kit_support::run_to(&mut mc, a.symbol("main").unwrap(), 50 * 120);
    mc.tape_eject();
    mc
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

/// Tape (the ROM's SA-BYTES and LD-BYTES through the guard) on the 48K
/// and the 128K: a CODE file with a header, loaded back; BREAK while
/// loading gives up (report D) with the machine as the game had it.
#[test]
fn save_round_trip_on_tape() {
    let a = machine_program();
    for model in [zx::Model::Spectrum48k, zx::Model::Spectrum128k] {
        let mut mc = boot_tape(model, &a, |_| {});
        assert_eq!(mc.peek(a.symbol("sav_best").unwrap()), SAV_TAPE, "{model:?}: no disk system: tape");
        assert_eq!(mc.peek(a.symbol("sav_media").unwrap()), 0);
        let data = put_data(&mut mc, 0x5A);
        let r = mcall(&mut mc, &a, "sav_save", regs(&a, SAV_TAPE, 30, "t_name"), 400).expect("sav_save returned");
        assert!(!r.carry, "{model:?}: saved ({r:?})");
        let tap = mc.take_saved_tape().expect("a saved tape");
        let blocks = tap_blocks(&tap);
        assert_eq!(blocks.len(), 2, "{model:?}: a header and a block");
        let h = &blocks[0];
        assert_eq!((h[0], h[1]), (0, 3), "a CODE header");
        assert_eq!(&h[2..12], b"K5TEST    ");
        assert_eq!(u16::from_le_bytes([h[12], h[13]]), 38, "the length");
        assert_eq!(u16::from_le_bytes([h[14], h[15]]), front_end::SAV_BUF, "the start");
        assert_eq!(blocks[1][0], 0xFF);
        assert_eq!(&blocks[1][1..blocks[1].len() - 1], &block(&data)[..], "{model:?}: the block");
        // Loaded back (other data in the way first).
        put_data(&mut mc, 0x11);
        mc.load_file("save.tap", &tap).unwrap();
        let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_TAPE, 30, "t_name"), 400).expect("sav_load returned");
        assert!(!r.carry, "{model:?}: loaded ({r:?})");
        assert_eq!(get_data(&mc), data, "{model:?}: the data loaded");
        // No tape: LD-BYTES waits; BREAK gives up.
        mc.tape_eject();
        let kept = put_data(&mut mc, 0x22);
        let sled = a.symbol("sled").unwrap();
        let main = a.symbol("main").unwrap();
        kit_support::run_to(&mut mc, main, 10);
        let ld = a.symbol("sav_load").unwrap();
        mc.poke(sled + 1, ld as u8);
        mc.poke(sled + 2, (ld >> 8) as u8);
        {
            let r = regs(&a, SAV_TAPE, 30, "t_name");
            let c = mc.cpu_mut();
            (c.pc, c.af, c.hl, c.de, c.bc, c.iff1, c.iff2, c.halted) = (sled, r[0], r[1], r[2], r[3], true, true, false);
        }
        for _ in 0..25 {
            mc.run_frame();
        }
        assert_ne!(mc.cpu().pc, sled + 3, "{model:?}: waits for a tape");
        mc.key(zx::Key::Caps, true);
        mc.key(zx::Key::Space, true);
        kit_support::run_to(&mut mc, sled + 3, 50);
        mc.key(zx::Key::Caps, false);
        mc.key(zx::Key::Space, false);
        let c = mc.cpu();
        assert_eq!((c.af & 1, c.af >> 8), (1, 0x0C), "{model:?}: carry, SAV_EBREAK");
        assert!(c.iff1 && c.im == 2 && c.i == 0xBE, "{model:?}: IM 2 and interrupts back after BREAK");
        assert_eq!(get_data(&mc), kept, "{model:?}: the data untouched");
        mc.cpu_mut().pc = main;
        eprintln!("{model:?}: tape: saved {} bytes (header + block), loaded back; BREAK: carry, A = 0C", tap.len());
    }
}


const ESXDOS: &str = "/root/thingy/third_party/esxdos/0.8.9";
const TRDOS: &str = "/root/thingy/third_party/trdos/trdos503.rom";

/// Boot to the BASIC prompt (a disk system's start included), poke the
/// program and jump to it (as RANDOMIZE USR would); run to `main`.
fn boot_poke(model: zx::Model, a: &z80_asm::Assembly, setup: impl FnOnce(&mut zx::Machine)) -> zx::Machine {
    let mut mc = zx::Machine::new(model);
    mc.set_options(zx::Options { tape_sound: false, ..Default::default() });
    setup(&mut mc);
    let mut up = false;
    for _ in 0..50 * 40 {
        mc.run_frame();
        if ferrite_games::harness::screen_text(&mc).iter().any(|l| l.contains("1982 Sinclair Research")) {
            up = true;
            break;
        }
    }
    assert!(up, "{model:?}: no BASIC prompt");
    for _ in 0..25 {
        mc.run_frame();
    }
    kit_support::poke_chunks(&mut mc, a);
    mc.cpu_mut().pc = a.symbol("start").unwrap();
    mc.cpu_mut().halted = false;
    kit_support::run_to(&mut mc, a.symbol("main").unwrap(), 50);
    mc
}

/// An SD card with esxDOS's files (SYS, BIN) and `extra`.
fn esx_card() -> Vec<u8> {
    fn files(dir: &std::path::Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        entries.sort();
        for p in entries {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            if p.is_dir() {
                files(&p, &path, out);
            } else {
                out.push((path, std::fs::read(&p).unwrap()));
            }
        }
    }
    let dir = std::path::Path::new(ESXDOS);
    let mut card = Vec::new();
    files(&dir.join("SYS"), "SYS", &mut card);
    files(&dir.join("BIN"), "BIN", &mut card);
    card.push(("TMP/.keep".into(), Vec::new()));
    zx::divmmc::fat::card_image(&card, 64).unwrap()
}

/// A file in the root directory of a card made by card_image (FAT16, the
/// partition at sector 2048).
fn card_file(img: &[u8], want: &str) -> Option<Vec<u8>> {
    let p = 2048 * 512;
    let rd16 = |o: usize| u16::from_le_bytes([img[o], img[o + 1]]) as usize;
    let (bps, spc, reserved, nfats, root_entries, fatsz) = (rd16(p + 11), img[p + 13] as usize, rd16(p + 14), img[p + 16] as usize, rd16(p + 17), rd16(p + 22));
    let fat = p + reserved * bps;
    let root = fat + nfats * fatsz * bps;
    let data = root + root_entries * 32;
    for i in 0..root_entries {
        let e = root + i * 32;
        if img[e] == 0 {
            break;
        }
        if img[e] == 0xE5 || img[e + 11] == 0x0F {
            continue;
        }
        let name = String::from_utf8_lossy(&img[e..e + 8]).trim_end().to_string();
        let ext = String::from_utf8_lossy(&img[e + 8..e + 11]).trim_end().to_string();
        if format!("{name}.{ext}") != want {
            continue;
        }
        let size = u32::from_le_bytes([img[e + 28], img[e + 29], img[e + 30], img[e + 31]]) as usize;
        let mut cl = rd16(e + 26);
        let mut bytes = Vec::new();
        while (2..0xFFF0).contains(&cl) && bytes.len() < size {
            let s = data + (cl - 2) * spc * bps;
            bytes.extend_from_slice(&img[s..s + spc * bps]);
            cl = rd16(fat + cl * 2);
        }
        bytes.truncate(size);
        return Some(bytes);
    }
    None
}

/// esxDOS on a DivMMC (48K and 128K): NAME.SAV written and read back; a
/// missing file and a block of another size refused; no DivMMC: none.
#[test]
fn save_round_trip_on_esxdos() {
    if !std::path::Path::new(ESXDOS).exists() {
        eprintln!("skipped: no esxDOS at {ESXDOS} (third_party, not bundled)");
        return;
    }
    let a = machine_program();
    let fw = std::fs::read(format!("{ESXDOS}/ESXMMC.BIN")).unwrap();
    for model in [zx::Model::Spectrum48k, zx::Model::Spectrum128k] {
        let mut mc = boot_poke(model, &a, |m| {
            m.attach_divmmc(fw.clone(), 128).unwrap();
            m.divmmc_insert_card(0, esx_card()).unwrap();
        });
        assert_eq!(mc.peek(a.symbol("sav_media").unwrap()), 1, "{model:?}: esxDOS found");
        assert_eq!(mc.peek(a.symbol("sav_best").unwrap()), SAV_ESX, "{model:?}: esxDOS best");
        let data = put_data(&mut mc, 0xA5);
        let r = mcall(&mut mc, &a, "sav_save", regs(&a, SAV_ESX, 30, "t_name"), 50).expect("returned");
        assert!(!r.carry, "{model:?}: saved ({r:?})");
        let img = mc.divmmc_card(0).unwrap().0.to_vec();
        assert_eq!(card_file(&img, "K5TEST.SAV"), Some(block(&data)), "{model:?}: K5TEST.SAV on the card");
        // Saved again (overwritten), then loaded back.
        let data = put_data(&mut mc, 0x3C);
        let r = mcall(&mut mc, &a, "sav_save", regs(&a, SAV_ESX, 30, "t_name"), 50).unwrap();
        assert!(!r.carry);
        put_data(&mut mc, 0x99);
        let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_ESX, 30, "t_name"), 50).unwrap();
        assert!(!r.carry, "{model:?}: loaded ({r:?})");
        assert_eq!(get_data(&mc), data, "{model:?}: the data loaded");
        // Refused: no such file (esxDOS error 5), another size (the
        // header's length: SAV_EBAD), the data untouched.
        let kept = put_data(&mut mc, 0x77);
        let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_ESX, 30, "t_none"), 50).unwrap();
        assert_eq!((r.carry, r.a), (true, 5), "{model:?}: no such file");
        let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_ESX, 29, "t_name"), 50).unwrap();
        assert_eq!((r.carry, r.a), (true, 0xE0), "{model:?}: not this block (SAV_EBAD)");
        let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_ESX, 300, "t_name"), 50).unwrap();
        assert_eq!((r.carry, r.a), (true, 0xE1), "{model:?}: too big (SAV_EBIG)");
        assert_eq!(get_data(&mc), kept);
        let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_TRD, 30, "t_name"), 50).unwrap();
        assert_eq!((r.carry, r.a), (true, 0xE2), "{model:?}: no TR-DOS (SAV_ENONE)");
        eprintln!("{model:?}: esxDOS: K5TEST.SAV written, overwritten, read back; refused: no file (5), other size (E0), too big (E1); TR-DOS none (E2)");
    }
    // No DivMMC: none found, sav_esx_ refuses.
    let mut mc = boot_poke(zx::Model::Spectrum48k, &a, |_| {});
    assert_eq!(mc.peek(a.symbol("sav_media").unwrap()), 0);
    let r = mcall(&mut mc, &a, "sav_save", regs(&a, SAV_ESX, 30, "t_name"), 50).unwrap();
    assert_eq!((r.carry, r.a), (true, 0xE2), "no esxDOS (SAV_ENONE)");
}

/// A TR-DOS disk that boots the program: boot (BASIC: CLEAR, LOAD
/// "game" CODE through TR-DOS, RANDOMIZE USR start) and game.
fn program_trd(a: &z80_asm::Assembly) -> zx::beta::Disk {
    let start = a.chunks.iter().map(|c| c.0).min().unwrap();
    let end = a.chunks.iter().map(|(s, d)| *s as usize + d.len()).max().unwrap();
    let mut code = vec![0u8; end - start as usize];
    for (s, d) in &a.chunks {
        code[(*s - start) as usize..][..d.len()].copy_from_slice(d);
    }
    let num = |n: u16| -> Vec<u8> {
        let mut v = n.to_string().into_bytes();
        v.extend_from_slice(&[0x0E, 0, 0, n as u8, (n >> 8) as u8, 0]);
        v
    };
    let mut basic = Vec::new();
    let mut line = |n: u16, body: Vec<u8>| {
        basic.extend_from_slice(&n.to_be_bytes());
        basic.extend_from_slice(&(body.len() as u16 + 1).to_le_bytes());
        basic.extend(body);
        basic.push(0x0D);
    };
    line(10, [vec![0xFD], num(start - 1)].concat()); // CLEAR
    line(20, [vec![0xF9, 0xC0], num(15619), b":".to_vec(), vec![0xEA], b":".to_vec(), vec![0xEF], b"\"game\"".to_vec(), vec![0xAF]].concat());
    line(30, [vec![0xF9, 0xC0], num(a.entry.unwrap())].concat()); // RANDOMIZE USR
    let mut file = basic.clone();
    file.extend_from_slice(&[0x80, 0xAA, 10, 0]);
    let mut d = zx::beta::Disk::new_trdos(80, 2, "K5TEST");
    d.add_file("boot", b'B', basic.len() as u16, basic.len() as u16, &file).unwrap();
    d.add_file("game", b'C', start, code.len() as u16, &code).unwrap();
    d
}

/// The drive's disk now.
fn disk_now(mc: &zx::Machine) -> zx::beta::Disk {
    zx::beta::Disk::from_trd(&mc.beta_disk(0).unwrap().0).unwrap()
}

/// TR-DOS on a Pentagon with a Beta 128, booted from the disk: a
/// one-sector CODE file made as TR-DOS makes one, written in place the
/// next time, read back; a missing file, another length, a write
/// protected disk refused (no "Retry, Abort, Ignore?" prompt).
#[test]
fn save_round_trip_on_trdos() {
    let Ok(rom) = std::fs::read(TRDOS) else {
        eprintln!("skipped: no TR-DOS ROM at {TRDOS} (third_party, not bundled)");
        return;
    };
    let a = machine_program();
    let disk = program_trd(&a);
    let boot = |image: &[u8]| {
        let mut mc = zx::Machine::new(zx::Model::Pentagon128);
        mc.set_options(zx::Options { tape_sound: false, ..Default::default() });
        mc.attach_beta128(rom.clone(), true).unwrap();
        mc.load_file("k5.trd", image).unwrap();
        kit_support::run_to(&mut mc, a.symbol("main").unwrap(), 50 * 60);
        mc
    };
    let mut mc = boot(&disk.to_trd());
    assert_eq!(mc.peek(a.symbol("sav_media").unwrap()), 2, "TR-DOS found");
    assert_eq!(mc.peek(a.symbol("sav_best").unwrap()), SAV_TRD);
    let files0 = disk_now(&mc).catalogue().len();
    let data = put_data(&mut mc, 0x6B);
    let r = mcall(&mut mc, &a, "sav_save", regs(&a, SAV_TRD, 30, "t_name"), 500).expect("returned");
    assert!(!r.carry, "saved ({r:?})");
    let d = disk_now(&mc);
    let cat = d.catalogue();
    assert_eq!(cat.len(), files0 + 1, "a new file");
    let e = cat.iter().find(|e| e.name() == "K5TEST").expect("K5TEST in the catalogue");
    assert_eq!((e.ext, e.start, e.length, e.sectors), (b'C', front_end::SAV_BUF, 38, 1));
    assert_eq!(&d.file_data(e)[..38], &block(&data)[..], "the block on the disk");
    let info = d.info().unwrap();
    // Saved again: in place (the catalogue as it was).
    let data = put_data(&mut mc, 0xC3);
    let r = mcall(&mut mc, &a, "sav_save", regs(&a, SAV_TRD, 30, "t_name"), 500).unwrap();
    assert!(!r.carry);
    let d = disk_now(&mc);
    assert_eq!(d.catalogue().len(), files0 + 1, "written in place");
    assert_eq!(d.info().unwrap(), info);
    // Loaded back; refused: no file, another length.
    put_data(&mut mc, 0x01);
    let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_TRD, 30, "t_name"), 500).unwrap();
    assert!(!r.carry, "loaded ({r:?})");
    assert_eq!(get_data(&mc), data, "the data loaded");
    let kept = put_data(&mut mc, 0x02);
    let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_TRD, 30, "t_none"), 500).unwrap();
    assert_eq!((r.carry, r.a), (true, 0xF0), "no such file");
    let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_TRD, 29, "t_name"), 500).unwrap();
    assert_eq!((r.carry, r.a), (true, 0xF0), "another length");
    let r = mcall(&mut mc, &a, "sav_load", regs(&a, SAV_ESX, 30, "t_name"), 500).unwrap();
    assert_eq!((r.carry, r.a), (true, 0xE2), "no esxDOS here");
    assert_eq!(get_data(&mc), kept);
    // Write protected: a disk error, no prompt, the game goes on.
    let mut wp = disk_now(&mc);
    wp.set_write_protected(true);
    let mut mc2 = boot(&disk.to_trd());
    mc2.beta_insert(0, &fdi(&wp)).unwrap();
    put_data(&mut mc2, 0x44);
    let r = mcall(&mut mc2, &a, "sav_save", regs(&a, SAV_TRD, 30, "t_name"), 50 * 20).expect("no prompt waiting for a key");
    assert_eq!((r.carry, r.a), (true, 0xF2), "write protected: SAV_EDISK");
    let r = mcall(&mut mc2, &a, "sav_load", regs(&a, SAV_TRD, 30, "t_name"), 500).unwrap();
    assert!(!r.carry, "and loads after it");
    eprintln!("TR-DOS: K5TEST <C> 38 bytes saved, written in place, read back; refused: no file (F0), other length (F0), no esxDOS (E2), write protected (F2)");
}

/// A disk as an FDI image (which keeps the write protection).
fn fdi(d: &zx::beta::Disk) -> Vec<u8> {
    let (cyls, sides) = (d.cylinders() as usize, d.sides() as usize);
    let (mut hdr, mut data) = (Vec::new(), Vec::new());
    for c in 0..cyls {
        for s in 0..sides {
            let toff = data.len() as u32;
            hdr.extend_from_slice(&toff.to_le_bytes());
            hdr.extend_from_slice(&[0, 0, 16]);
            for r in 1..=16u8 {
                let (mut bytes, _) = d.read_sector(c as u8, s as u8, r).unwrap_or((vec![0; 256], false));
                let soff = (data.len() as u32 - toff) as u16;
                hdr.extend_from_slice(&[c as u8, s as u8, r, 1, 0x02]);
                hdr.extend_from_slice(&soff.to_le_bytes());
                bytes.resize(256, 0);
                data.extend_from_slice(&bytes);
            }
        }
    }
    let mut out = b"FDI".to_vec();
    out.push(d.write_protected() as u8);
    out.extend_from_slice(&(cyls as u16).to_le_bytes());
    out.extend_from_slice(&(sides as u16).to_le_bytes());
    let text_off = 14 + hdr.len();
    out.extend_from_slice(&(text_off as u16).to_le_bytes());
    out.extend_from_slice(&(text_off as u16 + 1).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&hdr);
    out.push(0);
    out.extend_from_slice(&data);
    out
}

/// The Fuller joystick (port $7F) and the Kempston mouse through
/// read_input's extra control methods; an Issue 2 keyboard reads no
/// key down (bit 6 ignored) in every keyboard read.
#[test]
fn fuller_mouse_and_issue_2() {
    let a = machine_program();
    let s = |n: &str| a.symbol(n).unwrap();
    for issue2 in [false, true] {
        let mut mc = kit_support::start_machine(&a, zx::Model::Spectrum48k, "main");
        mc.set_options(zx::Options { tape_sound: false, kempston_mouse: true, issue2, ..Default::default() });
        let kv = s("KIT_VARS");
        let read = |mc: &mut zx::Machine| -> u8 {
            mcall(mc, &a, "read_input", [0; 4], 5).unwrap();
            mc.peek(kv + 75)
        };
        // Keys: nothing down, then P (right) and SPACE (fire).
        assert_eq!(read(&mut mc), 0, "issue2 {issue2}: no key down");
        let r = mcall(&mut mc, &a, "in_any", [0; 4], 5).unwrap();
        assert_eq!(mc.cpu().af & 0x40, 0x40, "issue2 {issue2}: in_any: Z ({r:?})");
        mcall(&mut mc, &a, "scan_key", [0; 4], 5).unwrap();
        assert_eq!(mc.cpu().af >> 8, 0xFF, "issue2 {issue2}: scan_key: none");
        mc.key(zx::Key::P, true);
        mc.key(zx::Key::Space, true);
        assert_eq!(read(&mut mc), 0x11, "issue2 {issue2}: P, SPACE");
        mc.release_all_keys();
        // Fuller: each direction and fire.
        mc.poke(kv + 74, 5); // in_mode: CTRL_FULL
        for (bits, want) in [(zx::JOY_RIGHT, 1), (zx::JOY_LEFT, 2), (zx::JOY_DOWN, 4), (zx::JOY_UP, 8), (zx::JOY_FIRE, 16), (zx::JOY_UP | zx::JOY_LEFT | zx::JOY_FIRE, 26), (0, 0)] {
            mc.joystick(zx::JoystickKind::Fuller, bits);
            assert_eq!(read(&mut mc), want, "Fuller {bits:02X}");
        }
        // The mouse: a move of IN_MOUSE_STEP or more is a direction for one
        // read; either button is fire.
        mc.poke(kv + 74, 6); // CTRL_MOUSE
        read(&mut mc);
        for ((dx, dy, b), want) in [((10, 0, 0), 1), ((0, 0, 0), 0), ((-10, 0, 0), 2), ((0, 10, 0), 4), ((0, -10, 0), 8), ((2, 0, 0), 0), ((0, 0, 1), 16), ((0, 0, 2), 16), ((12, -12, 1), 25)] {
            mc.mouse(dx, dy, b);
            assert_eq!(read(&mut mc), want, "mouse ({dx}, {dy}) buttons {b}");
            mc.mouse(0, 0, 0);
        }
        // in_any with the mouse: the buttons only.
        mc.mouse(30, 0, 0);
        mcall(&mut mc, &a, "in_any", [0; 4], 5).unwrap();
        assert_eq!(mc.cpu().af & 0x40, 0x40, "the mouse moved: not a press");
        mc.mouse(0, 0, 1);
        mcall(&mut mc, &a, "in_any", [0; 4], 5).unwrap();
        assert_eq!(mc.cpu().af & 0x40, 0, "a button: a press");
    }
}
