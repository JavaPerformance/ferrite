//! The Kit's pixel module (games/kit/pixel.asm) against Rust models of
//! the same algorithms: every pixel for the point routines; lines (all
//! from the centre to the border, 20,000 random), clipped lines, spans,
//! circles and discs compared with the model's screen, byte for byte.
//! XOR drawing is checked to touch every pixel once (drawing twice
//! leaves the screen clear). Calls run on a flat Z80 (ferrite_games::kit_support).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use ferrite_games::kit_support::{self, Cpu, Rng};

const PROGRAM: &str = "
        org $8000
scr_hi  equ $5B0D
GX_TAB  equ $9000
        include \"pixel.asm\"
";

fn cpu() -> Cpu {
    static C: OnceLock<Cpu> = OnceLock::new();
    C.get_or_init(|| {
        let mut c = Cpu::new(&kit_support::assemble(PROGRAM));
        let t = c.call_sym("gx_init");
        eprintln!("gx_init: {t} T");
        c
    })
    .clone()
}

fn cost(name: &str) -> zxc_contract::Cost {
    static C: OnceLock<BTreeMap<String, zxc_contract::Cost>> = OnceLock::new();
    let all = C.get_or_init(|| {
        let text = std::fs::read_to_string(ferrite_games::games_dir().join("kit/pixel.asm")).unwrap();
        let d = zxc_contract::parse_source(&text);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        d.contracts.iter().filter_map(|c| c.cost.clone().map(|k| (c.name.clone(), k))).collect()
    });
    all[name].clone()
}

/// The contract's cost holds for every (T-states, items) sample; on
/// failure, the base ranges the samples need with the contract's
/// per-item range.
fn costs_hold(name: &str, samples: &[(u64, u64)]) {
    let k = cost(name);
    let more = k.more.first().cloned();
    let (plo, phi) = more.as_ref().map_or((0.0, 0.0), |m| (m.min as f64, m.max as f64));
    let bad = samples.iter().filter(|(t, n)| !k.holds(*t, &|_| *n)).count();
    let lo = samples.iter().map(|(t, n)| *t as f64 - plo * *n as f64).fold(f64::MAX, f64::min);
    let hi = samples.iter().map(|(t, n)| *t as f64 - phi * *n as f64).fold(f64::MIN, f64::max);
    let tmin = samples.iter().map(|s| s.0).min().unwrap();
    let tmax = samples.iter().map(|s| s.0).max().unwrap();
    eprintln!("{name:<12} {:>6} calls {tmin}..{tmax} T; base {lo:.0}..{hi:.0} with {plo}..{phi} per item  (contract {k})", samples.len());
    assert!(bad == 0, "{name}: {bad} calls outside the contract's cost {k}");
}

/// As costs_hold, for a cost with two `per` items (counts n1, n2).
fn costs_hold2(name: &str, samples: &[(u64, u64, u64)]) {
    let k = cost(name);
    let items = k.items();
    for &(t, n1, n2) in samples {
        let count = |i: &str| if i == items[0] { n1 } else { n2 };
        eprintln!("{name:<12} {t} T for {n1} {} and {n2} {} (contract {k}: {:?})", items[0], items[1], k.bounds(&count));
        assert!(k.holds(t, &count), "{name}: {t} T outside the contract's cost {k}");
    }
}

/// Offset of pixel row y's byte column 0 in a screen-layout buffer.
fn row(y: u8) -> usize {
    let y = y as usize;
    ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2)
}

fn addr(x: u8, y: u8) -> usize {
    row(y) | (x as usize >> 3)
}

fn mask(x: u8) -> u8 {
    0x80 >> (x & 7)
}

const SCR: usize = 0x4000;

fn screen(c: &Cpu) -> &[u8] {
    &c.bus.mem[SCR..SCR + 6144]
}

fn clear(c: &mut Cpu) {
    c.bus.mem[SCR..SCR + 6144].fill(0);
}

fn set_mode(c: &mut Cpu, m: u8) {
    c.set_a(m);
    c.call_sym("gx_set_mode");
}

#[test]
fn points() {
    let c = cpu();
    let mut worst: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    let parts = kit_support::parallel(&c, 256 * 192, |c, range| {
        let mut r = Rng(range.start as u64 + 7);
        let mut t: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
        for i in range {
            let (x, y) = (i as u8, (i >> 8) as u8);
            let a = SCR + addr(x, y);
            let m = mask(x);
            for (name, want) in [("gx_plot", 0), ("gx_xplot", 1), ("gx_unplot", 2), ("gx_point", 3), ("gx_addr", 4)] {
                let v = r.u8();
                c.bus.mem[a] = v;
                c.set_a(x);
                c.cpu.de = y as u16;
                let at = c.sym(name);
                let tt = c.call(at);
                let e = t.entry(name).or_insert((u64::MAX, 0));
                *e = (e.0.min(tt), e.1.max(tt));
                let got = c.bus.mem[a];
                let ok = match want {
                    0 => got == v | m,
                    1 => got == v ^ m,
                    2 => got == v & !m,
                    3 => got == v && c.zero() == (v & m == 0),
                    _ => got == v && c.cpu.hl as usize == a && c.a() == m,
                };
                assert!(ok, "{name} ({x}, {y}): {v:02X} -> {got:02X}");
                assert_eq!(c.cpu.de, y as u16, "{name} keeps DE");
            }
        }
        t
    });
    for p in parts {
        for (n, (lo, hi)) in p {
            let e = worst.entry(n).or_insert((u64::MAX, 0));
            *e = (e.0.min(lo), e.1.max(hi));
        }
    }
    for (n, (lo, hi)) in worst {
        costs_hold(n, &[(lo, 1), (hi, 1)]);
    }
}

/// The line model: the pixels gx_line draws, in order.
fn line(mut x0: u8, mut y0: u8, mut x1: u8, mut y1: u8) -> Vec<(u8, u8)> {
    if y1 < y0 {
        (x0, y0, x1, y1) = (x1, y1, x0, y0);
    }
    let dy = (y1 - y0) as i32;
    let dx = x1 as i32 - x0 as i32;
    let sx = if dx < 0 { -1 } else { 1 };
    let adx = dx.abs();
    let (mut x, mut y) = (x0 as i32, y0 as i32);
    let mut out = Vec::new();
    if adx >= dy {
        let mut err = adx / 2;
        for _ in 0..=adx {
            out.push((x as u8, y as u8));
            x += sx;
            err -= dy;
            if err < 0 {
                err += adx;
                y += 1;
            }
        }
    } else {
        let mut err = dy / 2;
        for _ in 0..=dy {
            out.push((x as u8, y as u8));
            y += 1;
            err -= adx;
            if err < 0 {
                err += dy;
                x += sx;
            }
        }
    }
    out
}

fn model_screen(pixels: &[(u8, u8)]) -> Vec<u8> {
    let mut s = vec![0u8; 6144];
    for &(x, y) in pixels {
        s[addr(x, y)] ^= mask(x);
    }
    s
}

fn draw_line(c: &mut Cpu, p: (u8, u8, u8, u8)) -> u64 {
    c.cpu.hl = (p.0 as u16) << 8 | p.1 as u16;
    c.cpu.de = (p.2 as u16) << 8 | p.3 as u16;
    c.call_sym("gx_line")
}

#[test]
fn lines() {
    let mut cases: Vec<(u8, u8, u8, u8)> = Vec::new();
    for x in 0..=255u8 {
        cases.push((128, 96, x, 0));
        cases.push((128, 96, x, 191));
    }
    for y in 0..192u8 {
        cases.push((128, 96, 0, y));
        cases.push((128, 96, 255, y));
    }
    let mut r = Rng(11);
    for _ in 0..20_000 {
        let s = (r.u8() % 8) as u32; // short and long lines
        let (x0, y0) = (r.u8(), r.u8() % 192);
        let (x1, y1) = if s < 3 {
            (x0.wrapping_add(r.u8() % 16).wrapping_sub(8), ((y0 as i32 + (r.u8() % 16) as i32 - 8).clamp(0, 191)) as u8)
        } else {
            (r.u8(), r.u8() % 192)
        };
        cases.push((x0, y0, x1, y1));
    }
    cases.push((0, 0, 255, 191));
    cases.push((255, 0, 0, 191));
    cases.push((0, 5, 255, 5));
    cases.push((7, 0, 7, 191));
    let mut c = cpu();
    set_mode(&mut c, 1);
    let res = kit_support::parallel(&c, cases.len() as u32, |c, range| {
        let mut samples = Vec::new();
        for i in range {
            let p = cases[i as usize];
            clear(c);
            let px = line(p.0, p.1, p.2, p.3);
            let t = draw_line(c, p);
            let mut seen = std::collections::HashSet::new();
            assert!(px.iter().all(|q| seen.insert(*q)), "model draws a pixel twice: {p:?}");
            assert!(screen(c) == &model_screen(&px)[..], "line {p:?}");
            samples.push((t, px.len() as u64));
            draw_line(c, (p.2, p.3, p.0, p.1)); // XOR again, from the other end
            assert!(screen(c).iter().all(|b| *b == 0), "line {p:?} drawn back from the other end");
        }
        samples
    });
    costs_hold("gx_line", &res.concat());
    // OR and clear modes draw the same pixels.
    let p = (3, 7, 250, 180);
    let px = line(p.0, p.1, p.2, p.3);
    set_mode(&mut c, 0);
    clear(&mut c);
    draw_line(&mut c, p);
    draw_line(&mut c, p);
    assert!(screen(&c) == &model_screen(&px)[..], "OR");
    set_mode(&mut c, 2);
    c.bus.mem[SCR..SCR + 6144].fill(0xFF);
    draw_line(&mut c, p);
    let inv: Vec<u8> = model_screen(&px).iter().map(|b| !b).collect();
    assert!(screen(&c) == &inv[..], "clear");
}

/// Spans: the model of gx_hline / gx_span2 (pattern replaces pixels).
fn span(s: &mut [u8], x0: u8, x1: u8, y: u8, pat: u8) {
    for x in x0..=x1 {
        let a = addr(x, y);
        s[a] = (s[a] & !mask(x)) | (pat & mask(x));
    }
}

#[test]
fn spans() {
    let mut c = cpu();
    let mut r = Rng(5);
    let mut base: Vec<u8> = (0..6144).map(|_| r.u8()).collect();
    let (mut s1, mut s2) = (Vec::new(), Vec::new());
    // Whole bytes between the two ends of a span.
    let inner = |x0: u8, x1: u8| ((x1 >> 3) as u64).saturating_sub((x0 >> 3) as u64 + 1);
    for i in 0..20_000 {
        let (a, b, y) = (r.u8(), r.u8(), r.u8() % 192);
        let (x0, x1) = (a.min(b), a.max(b));
        let (p1, p2) = (r.u8(), r.u8());
        c.bus.mem[SCR..SCR + 6144].copy_from_slice(&base);
        c.poke(c.sym("gx_pat"), p1);
        c.poke(c.sym("gx_pat2"), p2);
        c.set_a(x0);
        c.cpu.de = x1 as u16;
        c.cpu.bc = y as u16;
        if i % 2 == 0 {
            let t = c.call_sym("gx_hline");
            span(&mut base, x0, x1, y, p1);
            s1.push((t, inner(x0, x1)));
        } else {
            let split = r.u8();
            c.cpu.bc = (split as u16) << 8 | y as u16;
            let t = c.call_sym("gx_span2");
            let mut n = 0;
            if split > x0 {
                span(&mut base, x0, x1.min(split - 1), y, p1);
                n += inner(x0, x1.min(split - 1));
            }
            if split <= x1 {
                span(&mut base, split.max(x0), x1, y, p2);
                n += inner(split.max(x0), x1);
            }
            s2.push((t, n));
        }
        assert!(screen(&c) == &base[..], "span {i}: {x0}..{x1} row {y}");
    }
    costs_hold("gx_hline", &s1);
    costs_hold("gx_span2", &s2);
    // A rectangle filled and outlined.
    let bx = c.sym("gx_cp") + 16; // scratch inside the tables' page (unused here)
    clear(&mut c);
    let mut want = vec![0u8; 6144];
    for (x0, y0, x1, y1) in [(10u8, 20u8, 100u8, 60u8), (200, 100, 200, 150), (30, 170, 31, 170)] {
        c.put(bx, &[x0, y0, x1, y1]);
        c.poke(c.sym("gx_pat"), 0xFF);
        c.cpu.hl = bx;
        let t = c.call_sym("gx_fill");
        costs_hold2("gx_fill", &[(t, (y1 - y0 + 1) as u64, (y1 - y0 + 1) as u64 * inner(x0, x1))]);
        for y in y0..=y1 {
            span(&mut want, x0, x1, y, 0xFF);
        }
        assert!(screen(&c) == &want[..], "fill {x0} {y0} {x1} {y1}");
        set_mode(&mut c, 1);
        c.put(bx, &[x0, y0, x1, y1]);
        c.cpu.hl = bx;
        let t = c.call_sym("gx_rect"); // XOR the outline: each pixel once
        let mut n = 0;
        for x in x0..=x1 {
            for y in y0..=y1 {
                if x == x0 || x == x1 || y == y0 || y == y1 {
                    want[addr(x, y)] ^= mask(x);
                    n += 1;
                }
            }
        }
        costs_hold("gx_rect", &[(t, n)]);
        assert!(screen(&c) == &want[..], "rect {x0} {y0} {x1} {y1}");
    }
}

trait Put {
    fn put(&mut self, a: u16, b: &[u8]);
}
impl Put for Cpu {
    fn put(&mut self, a: u16, b: &[u8]) {
        self.bus.mem[a as usize..a as usize + b.len()].copy_from_slice(b);
    }
}

/// The midpoint circle's steps: (x, y) for y = 0.. while x >= y.
fn midpoint(r: u8) -> Vec<(i32, i32)> {
    let (mut x, mut y, mut d) = (r as i32, 0i32, 1 - r as i32);
    let mut out = Vec::new();
    while x >= y {
        out.push((x, y));
        y += 1;
        if d < 0 {
            d += 2 * y + 1;
        } else {
            x -= 1;
            d += 2 * (y - x) + 1;
        }
    }
    out
}

#[test]
fn circles() {
    let mut c = cpu();
    set_mode(&mut c, 1);
    let (mut cs, mut ds) = (Vec::new(), Vec::new());
    for r in 0..96u8 {
        let (cx, cy) = (128i32, 96i32);
        let mut px = Vec::new();
        for (x, y) in midpoint(r) {
            let mut four = |a: i32, b: i32| {
                px.push((cx + a, cy + b));
                if a != 0 {
                    px.push((cx - a, cy + b));
                }
                if b != 0 {
                    px.push((cx + a, cy - b));
                    if a != 0 {
                        px.push((cx - a, cy - b));
                    }
                }
            };
            four(x, y);
            if x != y {
                four(y, x);
            }
        }
        let px: Vec<(u8, u8)> = px.into_iter().filter(|p| p.1 < 192).map(|(x, y)| (x as u8, y as u8)).collect();
        let mut seen = std::collections::HashSet::new();
        assert!(px.iter().all(|q| seen.insert(*q)), "r {r}: a pixel twice");
        clear(&mut c);
        c.cpu.hl = 128 << 8 | 96;
        c.set_a(r);
        let t = c.call_sym("gx_circle");
        cs.push((t, px.len() as u64));
        assert!(screen(&c) == &model_screen(&px)[..], "circle r {r}");
        // The disc: the same steps, rows filled.
        let mut want = vec![0u8; 6144];
        for (x, y) in midpoint(r) {
            for (hw, d) in [(x, y), (y, x)] {
                for row in [cy + d, cy - d] {
                    if (0..192).contains(&row) {
                        span(&mut want, (cx - hw) as u8, (cx + hw) as u8, row as u8, 0xAA);
                    }
                }
            }
        }
        if r < 96 {
            clear(&mut c);
            c.poke(c.sym("gx_pat"), 0xAA);
            c.cpu.hl = 128 << 8 | 96;
            c.set_a(r);
            let t = c.call_sym("gx_disc");
            ds.push((t, midpoint(r).len() as u64));
            assert!(screen(&c) == &want[..], "disc r {r}");
        }
    }
    costs_hold("gx_circle", &cs);
    costs_hold("gx_disc", &ds);
}

#[test]
fn clipped_lines() {
    use zx_gfx::raster::clip_line;
    let mut c = cpu();
    set_mode(&mut c, 1);
    let mut r = Rng(17);
    let (mut samples, mut cuts) = (Vec::new(), Vec::new());
    let buf = 0xA000u16;
    let mut drawn = 0;
    let n = 30_000;
    for i in 0..n {
        let v = if i % 4 == 0 {
            [0, 0, 255, 191]
        } else {
            let (a, b) = (r.u8(), r.u8());
            let (cc, d) = (r.u8() % 192, r.u8() % 192);
            [a.min(b), cc.min(d), a.max(b), cc.max(d)]
        };
        let span = [32767, 16000, 700, 300][i % 4];
        let mut pt = || {
            let mut k = |m: i32| ((r.next_u64() % (2 * span as u64)) as i32 - span + m).clamp(-32768, 32767);
            (k(128), k(96))
        };
        let (p, q) = (pt(), pt());
        clear(&mut c);
        let vat = c.sym("gx_view");
        c.put(vat, &v);
        let mut bytes = Vec::new();
        for n in [p.0, p.1, q.0, q.1] {
            bytes.extend_from_slice(&(n as i16).to_le_bytes());
        }
        c.put(buf, &bytes);
        c.cpu.hl = buf;
        let at = c.sym("gx_line_clip");
        let t = c.try_call(at, 1_000_000).unwrap_or_else(|e| panic!("clip {p:?} {q:?} view {v:?}: {e}"));
        let want = match clip_line(p, q, v) {
            Some((a, b)) => {
                drawn += 1;
                let px = line(a.0 as u8, a.1 as u8, b.0 as u8, b.1 as u8);
                let inside = |e: (i32, i32)| e.0 >= v[0] as i32 && e.0 <= v[2] as i32 && e.1 >= v[1] as i32 && e.1 <= v[3] as i32;
                assert!(inside(a) && inside(b));
                if (a, b) != (p, q) {
                    cuts.push((t, px.len() as u64));
                }
                samples.push((t, px.len() as u64));
                model_screen(&px)
            }
            None => {
                samples.push((t, 0));
                vec![0u8; 6144]
            }
        };
        assert!(screen(&c) == &want[..], "clip {p:?} {q:?} view {v:?}");
    }
    eprintln!("gx_line_clip: {drawn} of {n} visible, {} clipped", cuts.len());
    costs_hold("gx_line_clip", &samples);
    // Clipping's own cost: the clipped calls less gx_line's per-pixel part.
    let over: Vec<u64> = cuts.iter().map(|(t, n)| t - 92 * n).collect();
    eprintln!("gx_line_clip: clipped calls {}..{} T besides 92 T a pixel", over.iter().min().unwrap(), over.iter().max().unwrap());
}

/// gx_clear_view and gx_copy_view against the model's runs, for many
/// views (whole thirds, parts of thirds, single character rows); the
/// bytes outside the runs keep their values.
#[test]
fn view_clear_and_copy() {
    use zx_gfx::raster::{clear_view, copy_view, view_spans};
    let mut c = cpu();
    let mut r = Rng(0xC1EA);
    let (mut clr, mut cpy) = (Vec::new(), Vec::new());
    let mut views = vec![[0u8, 0, 255, 127], [0, 0, 255, 191], [0, 64, 255, 191], [0, 8, 255, 15], [0, 7, 255, 8], [0, 0, 255, 7], [9, 100, 30, 100]];
    for _ in 0..300 {
        let (a, b) = (r.u8() % 192, r.u8() % 192);
        views.push([r.u8() % 50, a.min(b), 200, a.max(b)]);
    }
    let vat = c.sym("gx_view");
    for v in views {
        c.put(vat, &v);
        let junk: Vec<u8> = (0..6144).map(|_| r.u8()).collect();
        c.bus.mem[SCR..SCR + 6144].copy_from_slice(&junk);
        let fill = r.u8();
        c.set_a(fill);
        let t = c.call_sym("gx_clear_view");
        let mut want = junk.clone();
        clear_view(&mut want, v, fill);
        assert!(screen(&c) == &want[..], "gx_clear_view {v:?}");
        let bytes: usize = view_spans(v).iter().map(|s| s.1).sum();
        clr.push((t, bytes as u64));
        // Copy a buffer at $C000 to the screen.
        let src: Vec<u8> = (0..6144).map(|_| r.u8()).collect();
        c.bus.mem[0xC000..0xC000 + 6144].copy_from_slice(&src);
        c.bus.mem[SCR..SCR + 6144].copy_from_slice(&junk);
        c.set_a(0xC0);
        c.cpu.de = 0x40;
        let t = c.call_sym("gx_copy_view");
        let mut want = junk.clone();
        copy_view(&src, &mut want, v);
        assert!(screen(&c) == &want[..], "gx_copy_view {v:?}");
        cpy.push((t, bytes as u64));
    }
    costs_hold("gx_clear_view", &clr);
    costs_hold("gx_copy_view", &cpy);
    for (name, s) in [("gx_clear_view", &clr), ("gx_copy_view", &cpy)] {
        let k = s.iter().find(|x| x.1 == 4096).unwrap();
        eprintln!("{name}: 4 KB (256x128) {} T, {:.2} T a byte", k.0, k.0 as f64 / 4096.0);
    }
}

/// gx_flood against the model (the same spans, the same seed order and
/// limit): outlines of random triangles and boxes, seeds inside and out,
/// in random views; with few enough seeds the fill is the whole
/// 4-connected region (checked by a breadth-first fill).
#[test]
fn flood() {
    use zx_gfx::raster::{self, Mode};
    let c0 = cpu();
    let res = kit_support::parallel(&c0, 400, |c, range| {
        let mut out = Vec::new();
        for i in range {
            let mut r = Rng(0xF100D + i as u64);
            let v = if i % 2 == 0 { [0, 0, 255, 191] } else { [r.u8() % 60, r.u8() % 50, 180 + r.u8() % 76, 130 + r.u8() % 62] };
            let mut model = vec![0u8; 6144];
            for _ in 0..(1 + i % 5) {
                let p: Vec<(u8, u8)> = (0..3).map(|_| (r.u8(), r.u8() % 192)).collect();
                for k in 0..3 {
                    raster::draw_line(&mut model, p[k], p[(k + 1) % 3], Mode::Or);
                }
            }
            for _ in 0..(i % 40) {
                let (x, y) = (r.u8(), r.u8() % 192);
                raster::put(&mut model, x, y, Mode::Or);
            }
            c.bus.mem[SCR..SCR + 6144].copy_from_slice(&model);
            let vat = c.sym("gx_view");
            c.put(vat, &v);
            let (x, y) = (r.u8(), r.u8() % 192);
            let before = model.clone();
            let spans = raster::flood(&mut model, v, x, y, 64);
            c.set_a(x);
            c.cpu.de = y as u16;
            let at = c.sym("gx_flood");
            let t = c.try_call(at, 400_000_000).unwrap_or_else(|e| panic!("flood {i}: {e}"));
            assert!(screen(c) == &model[..], "gx_flood {i} from ({x}, {y}) in {v:?}");
            // The whole region when few seeds were needed.
            let inside = |x: i32, y: i32| x >= v[0] as i32 && x <= v[2] as i32 && y >= v[1] as i32 && y <= v[3] as i32;
            if inside(x as i32, y as i32) && !raster::get(&before, x, y) {
                let mut seen = before.clone();
                let mut q = vec![(x as i32, y as i32)];
                while let Some((x, y)) = q.pop() {
                    if !inside(x, y) || raster::get(&seen, x as u8, y as u8) {
                        continue;
                    }
                    raster::put(&mut seen, x as u8, y as u8, Mode::Or);
                    q.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
                }
                if seen != model {
                    out.push((t, spans as u64, false));
                    continue;
                }
            }
            out.push((t, spans as u64, true));
        }
        out
    });
    let all: Vec<_> = res.concat();
    let whole = all.iter().filter(|x| x.2).count();
    let worst = all.iter().map(|x| x.0).max().unwrap();
    let px = all.iter().map(|x| x.1).sum::<u64>();
    eprintln!("gx_flood: {whole} of {} fills complete (the rest ran out of seeds); {px} spans; worst {worst} T", all.len());
    assert!(whole * 10 >= all.len() * 9, "most fills are complete");
}

#[test]
fn targets() {
    let mut c = cpu();
    for base in [0xC0u8, 0xA0, 0x40, 0xC0] {
        c.set_a(base);
        let t = c.call_sym("gx_target");
        costs_hold("gx_target", &[(t, 1)]);
        let b = (base as usize) << 8;
        c.bus.mem[b..b + 6144].fill(0);
        c.set_a(255);
        c.cpu.de = 191;
        c.call_sym("gx_plot");
        assert_eq!(c.bus.mem[b + addr(255, 191)], 1, "plot into ${base:02X}");
        set_mode(&mut c, 1);
        draw_line(&mut c, (0, 0, 255, 191));
        let px = line(0, 0, 255, 191);
        let mut want = model_screen(&px);
        want[addr(255, 191)] ^= 1;
        assert!(c.bus.mem[b..b + 6144] == want[..], "line into ${base:02X}");
    }
    c.bus.mem[0x5B0D] = 0xC0;
    c.call_sym("gx_screen");
    assert_eq!(c.peek(c.sym("gx_tgt")), 0xC0);
}


/// The small routines the other tests do not time: gx_set_mode (each
/// mode), gx_pset (every point, each mode, and rows below the screen),
/// gx_down / gx_up (every row), gx_vline and gx_hline2 (results too),
/// gx_mid0 / gx_mid (every radius, every step: the midpoint model),
/// gx_screen and gx_init.
#[test]
fn small_routines() {
    let mut c = cpu();
    let mut modes = Vec::new();
    for m in [0u8, 1, 2, 0] {
        c.set_a(m);
        modes.push((c.call_sym("gx_set_mode"), 1));
    }
    costs_hold("gx_set_mode", &modes);
    let mut pset = Vec::new();
    for m in 0..3u8 {
        set_mode(&mut c, m);
        clear(&mut c);
        for y in (0..=255u8).step_by(3) {
            for x in (0..=255u8).step_by(5) {
                let was = if y < 192 { c.bus.mem[SCR + addr(x, y)] } else { 0 };
                c.set_a(x);
                c.cpu.de = y as u16;
                pset.push((c.call_sym("gx_pset"), 1));
                if y < 192 {
                    let now = c.bus.mem[SCR + addr(x, y)];
                    let want = [was | mask(x), was ^ mask(x), was & !mask(x)][m as usize];
                    assert_eq!(now, want, "gx_pset mode {m} at ({x}, {y})");
                }
            }
        }
    }
    costs_hold("gx_pset", &pset);
    set_mode(&mut c, 0);
    let (mut down, mut up) = (Vec::new(), Vec::new());
    for y in 0..192u8 {
        let a = (SCR + row(y)) as u16;
        c.cpu.hl = a;
        down.push((c.call_sym("gx_down"), 1));
        if y < 191 {
            assert_eq!(c.cpu.hl as usize, SCR + row(y + 1), "gx_down from row {y}");
        }
        c.cpu.hl = a;
        up.push((c.call_sym("gx_up"), 1));
        if y > 0 {
            assert_eq!(c.cpu.hl as usize, SCR + row(y - 1), "gx_up from row {y}");
        }
    }
    costs_hold("gx_down", &down);
    costs_hold("gx_up", &up);
    let mut rng = Rng(0x7E57);
    let (mut vl, mut h2) = (Vec::new(), Vec::new());
    for _ in 0..2000 {
        clear(&mut c);
        let x = rng.u8();
        let (mut y0, mut y1) = (rng.u8() % 192, rng.u8() % 192);
        if y0 > y1 {
            (y0, y1) = (y1, y0);
        }
        c.set_a(x);
        c.cpu.de = y0 as u16;
        c.cpu.bc = y1 as u16;
        vl.push((c.call_sym("gx_vline"), (y1 - y0 + 1) as u64));
        let px: Vec<(u8, u8)> = (y0..=y1).map(|y| (x, y)).collect();
        assert!(screen(&c) == &model_screen(&px)[..], "gx_vline x {x}, y {y0}-{y1}");
        clear(&mut c);
        let (mut x0, mut x1) = (rng.u8(), rng.u8());
        if x0 > x1 {
            (x0, x1) = (x1, x0);
        }
        let y = rng.u8() % 192;
        c.poke(c.sym("gx_pat2"), 0xFF);
        c.set_a(x0);
        c.cpu.de = x1 as u16;
        c.cpu.bc = y as u16;
        let t = c.call_sym("gx_hline2");
        h2.push((t, (x1 / 8 - x0 / 8 + 1) as u64));
        let px: Vec<(u8, u8)> = (x0..=x1).map(|x| (x, y)).collect();
        assert!(screen(&c) == &model_screen(&px)[..], "gx_hline2 x {x0}-{x1}, y {y}");
    }
    costs_hold("gx_vline", &vl);
    costs_hold("gx_hline2", &h2);
    let (mut m0, mut m1) = (Vec::new(), Vec::new());
    for r in 0..128u8 {
        c.set_a(r);
        m0.push((c.call_sym("gx_mid0"), 1));
        let (mut x, mut y, mut err) = (r as i32, 0i32, 1 - r as i32);
        assert_eq!((c.cpu.bc >> 8, c.cpu.bc & 0xFF, c.cpu.de as i16 as i32), (x as u16, 0, err), "gx_mid0 {r}");
        while y < x {
            m1.push((c.call_sym("gx_mid"), 1));
            y += 1;
            if err < 0 {
                err += 2 * y + 1;
            } else {
                x -= 1;
                err += 2 * (y - x) + 1;
            }
            assert_eq!((c.cpu.bc >> 8, c.cpu.bc & 0xFF, c.cpu.de as i16 as i32), (x as u16, y as u16, err), "gx_mid r {r}");
        }
    }
    costs_hold("gx_mid0", &m0);
    costs_hold("gx_mid", &m1);
    let mut scr = Vec::new();
    for hi in [0x40u8, 0xC0, 0x40] {
        c.bus.mem[0x5B0D] = hi;
        scr.push((c.call_sym("gx_screen"), 1));
        assert_eq!(c.peek(c.sym("gx_tgt")), hi);
    }
    costs_hold("gx_screen", &scr);
    let t = c.call_sym("gx_init");
    eprintln!("gx_init again: {t} T");
}
