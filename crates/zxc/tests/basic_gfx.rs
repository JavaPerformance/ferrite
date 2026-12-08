//! BASIC graphics (M6): PLOT, DRAW (lines and arcs), CIRCLE, POINT, ATTR,
//! SCREEN$ on the Kit's pixel routines (default) and ROM-exact
//! (`--sinclair`), against the ROM's BASIC and zxbc.

mod common;

use common::rom;
use zxc::run::Session;
use zxc::{Options, Profile, SourceFile};

fn screen(m: &zx::Machine) -> Vec<u8> {
    (0x4000u16..0x5B00).map(|a| m.peek(a)).collect()
}

/// zxbc's screen for a program (None without zxbc).
fn zxbc_screen(src: &str) -> Option<Vec<u8>> {
    let z = zxc::zxbc::find()?;
    let out = zxc::zxbc::compile(&z, &[("main.bas".into(), src.into())], &Default::default()).unwrap_or_else(|e| panic!("zxbc: {e}"));
    let r = Session::from_image(&out.image(), out.org, true).finish(200_000_000);
    let mut s = screen(&r.machine);
    s.extend((0x5C00u16..0x5D00).map(|a| r.machine.peek(a)));
    Some(s)
}


/// A tiny deterministic generator (tests are repeatable).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.next() % (hi - lo + 1) as u32) as i32
    }
}

fn build(src: &str, sinclair: bool, p: Profile) -> zxc::Build {
    let mut o = Options { profile: p, ..Options::default() };
    o.basic.sinclair = sinclair;
    zxc::build_basic(&[SourceFile::new("g.bas", src)], &[], &|_, _| None, &o).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")))
}

/// zxc's run of a program: the machine afterwards (and whether it
/// returned; a report leaves it in the ROM's editor).
fn zxc_run(src: &str, sinclair: bool, p: Profile) -> zxc::run::Run {
    let b = build(src, sinclair, p);
    Session::new(&b, None, false).finish(100_000_000)
}

fn zx_gfx_addr(x: u8, row: u8) -> usize {
    let r = row as usize;
    ((r & 0xC0) << 5) | ((r & 7) << 8) | ((r & 0x38) << 2) | (x as usize >> 3)
}

/// gx_line's pixels (games/kit/pixel.asm; zx_gfx::raster::line): from
/// the upper end down, the error from half the larger distance.
fn gx_line(mut x0: i32, mut y0: i32, mut x1: i32, mut y1: i32) -> Vec<(i32, i32)> {
    if y1 < y0 {
        (x0, y0, x1, y1) = (x1, y1, x0, y0);
    }
    let (dx, dy) = (x1 - x0, y1 - y0);
    let sx = if dx < 0 { -1 } else { 1 };
    let adx = dx.abs();
    let (mut x, mut y) = (x0, y0);
    let mut out = Vec::new();
    let (major, minor) = if adx >= dy { (adx, dy) } else { (dy, adx) };
    let mut err = major / 2;
    for _ in 0..=major {
        out.push((x, y));
        if adx >= dy {
            x += sx;
        } else {
            y += 1;
        }
        err -= minor;
        if err < 0 {
            err += major;
            if adx >= dy {
                y += 1;
            } else {
                x += sx;
            }
        }
    }
    out
}

/// The ROM's DRAW-LINE: the points after the start (BASIC coordinates).
fn rom_line(x0: i32, y0: i32, dx: i32, dy: i32) -> Vec<(i32, i32)> {
    let (sx, sy) = (if dx < 0 { -1 } else { 1 }, if dy < 0 { -1 } else { 1 });
    let (ax, ay) = (dx.abs(), dy.abs());
    let (h, l, straight) = if ax >= ay { (ax, ay, (sx, 0)) } else { (ay, ax, (0, sy)) };
    let (mut a, mut x, mut y) = (h / 2, x0, y0);
    let mut out = Vec::new();
    for _ in 0..h {
        a += l;
        let st = if a >= h {
            a -= h;
            (sx, sy)
        } else {
            straight
        };
        x += st.0;
        y += st.1;
        out.push((x, y));
    }
    out
}

/// A random picture of PLOTs and DRAWs with colours: the zxc source (y
/// shifted by `shift`) and the Sinclair listing (ROM coordinates), and
/// whether gx_line's pixels are the ROM's for every line.
fn picture(rng: &mut Rng, n: usize, shift: i32) -> (String, String, bool) {
    let mut bas = String::from("CLS\n");
    let mut rom = String::from("10 CLS\n");
    let mut ln = 20;
    let mut same = true;
    // Some cells with their own paper first.
    for _ in 0..6 {
        let (r, c, p) = (rng.range(0, 20), rng.range(0, 30), rng.range(0, 7));
        bas += &format!("PRINT AT {r}, {c}; PAPER {p}; \"  \"\n");
        rom += &format!("{ln} PRINT AT {r},{c}; PAPER {p};\"  \"\n");
        ln += 10;
    }
    let (mut x, mut y) = (rng.range(0, 255), rng.range(0, 175));
    bas += &format!("PLOT {x}, {}\n", y + shift);
    rom += &format!("{ln} PLOT {x},{y}\n");
    ln += 10;
    for _ in 0..n {
        let colour = |rng: &mut Rng| -> String {
            let mut s = String::new();
            for _ in 0..rng.range(0, 2) {
                s += &match rng.range(0, 5) {
                    0 => format!("INK {}; ", rng.range(0, 7)),
                    1 => format!("PAPER {}; ", rng.range(0, 7)),
                    2 => format!("BRIGHT {}; ", rng.range(0, 1)),
                    3 => "OVER 1; ".to_string(),
                    4 => "INVERSE 1; ".to_string(),
                    _ => format!("FLASH {}; ", rng.range(0, 1)),
                };
            }
            s
        };
        if rng.range(0, 3) == 0 {
            x = rng.range(0, 255);
            y = rng.range(0, 175);
            let c = colour(rng);
            bas += &format!("PLOT {c}{x}, {}\n", y + shift);
            rom += &format!("{ln} PLOT {}{x},{y}\n", c.replace("; ", ";"));
            ln += 10;
        }
        let (x1, y1) = (rng.range((x - 40).max(0), (x + 40).min(255)), rng.range((y - 40).max(0), (y + 40).min(175)));
        let (dx, dy) = (x1 - x, y1 - y);
        let c = colour(rng);
        bas += &format!("DRAW {c}{dx}, {dy}\n");
        rom += &format!("{ln} DRAW {}{dx},{dy}\n", c.replace("; ", ";"));
        ln += 10;
        let g: std::collections::BTreeSet<_> = gx_line(x, 175 - y, x1, 175 - y1).into_iter().filter(|p| *p != (x, 175 - y)).collect();
        let r: std::collections::BTreeSet<_> = rom_line(x, y, dx, dy).into_iter().map(|(a, b)| (a, 175 - b)).collect();
        same &= g == r;
        (x, y) = (x1, y1);
    }
    bas += "POKE 23728, 2\n";
    rom += &format!("{ln} POKE 23728,2\n");
    (bas, rom, same)
}

/// The top 22 character rows: pixels (176 lines) and attributes.
fn top(scr: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut p = Vec::new();
    for row in 0..176u8 {
        for xb in 0..32u8 {
            p.push(scr[zx_gfx_addr(xb * 8, row)]);
        }
    }
    (p, scr[6144..6144 + 22 * 32].to_vec())
}

/// --sinclair against the 48K ROM's BASIC: lines with colours, OVER and
/// INVERSE, pixel for pixel and attribute for attribute.
#[test]
fn sinclair_lines_are_the_roms() {
    let mut rng = Rng(11);
    for k in 0..12 {
        let (bas, rom, _) = picture(&mut rng, 14, 0);
        let z = zxc_run(&bas, true, Profile::Release);
        assert!(z.returned, "{bas}");
        let r = rom::rom_run(&rom, 200_000_000);
        assert_eq!(r.machine.peek(23610), 255, "the ROM stopped with a report:\n{rom}");
        let (zs, rs) = (screen(&z.machine), screen(&r.machine));
        assert!(top(&zs) == top(&rs), "picture {k} differs from the ROM's:\n{bas}");
        assert_eq!((z.machine.peek(0x5C7D), z.machine.peek(0x5C7E)), (r.machine.peek(0x5C7D), r.machine.peek(0x5C7E)), "COORDS");
    }
}

/// The default lines are gx_line's: where gx_line's pixels are the
/// ROM's, the whole picture (pixels, attributes, COORDS) is the ROM's,
/// 16 lines up; elsewhere every pixel is gx_line's.
#[test]
fn default_lines_are_the_kits() {
    let mut rng = Rng(5);
    let (mut same_n, mut checked) = (0, 0);
    while same_n < 6 || checked < 12 {
        let (bas, rom, same) = picture(&mut rng, if same_n < 6 { 3 } else { 10 }, 16);
        checked += 1;
        let z = zxc_run(&bas, false, Profile::Release);
        assert!(z.returned, "{bas}");
        if same {
            same_n += 1;
            let r = rom::rom_run(&rom, 200_000_000);
            assert!(top(&screen(&z.machine)) == top(&screen(&r.machine)), "differs from the ROM's:\n{bas}");
        }
    }
}
/// The set pixels of the top 176 lines (x, row).
fn pixels(scr: &[u8], rows: u8) -> std::collections::BTreeSet<(i32, i32)> {
    let mut out = std::collections::BTreeSet::new();
    for row in 0..rows {
        for x in 0..=255u8 {
            if scr[zx_gfx_addr(x, row)] & (0x80 >> (x & 7)) != 0 {
                out.insert((x as i32, row as i32));
            }
        }
    }
    out
}

/// Default lines without colours: exactly gx_line's pixels, wherever
/// they differ from the ROM's (ties of an even larger distance).
#[test]
fn default_line_pixels_are_gx_lines() {
    let mut rng = Rng(3);
    for _ in 0..6 {
        let mut src = String::from("CLS\n");
        let mut want = std::collections::BTreeSet::new();
        for _ in 0..20 {
            let (x0, y0) = (rng.range(0, 255), rng.range(0, 191));
            let (x1, y1) = (rng.range((x0 - 50).max(0), (x0 + 50).min(255)), rng.range((y0 - 50).max(0), (y0 + 50).min(191)));
            src += &format!("PLOT {x0}, {y0}: DRAW {}, {}\n", x1 - x0, y1 - y0);
            want.extend(gx_line(x0, 191 - y0, x1, 191 - y1));
        }
        let z = zxc_run(&src, false, Profile::Release);
        assert!(z.returned);
        assert!(pixels(&screen(&z.machine), 192) == want, "{src}");
    }
}

/// gx_circle's midpoint circle (pixel.asm): (cx +- x, cy +- y) and the
/// swapped points while y <= x.
fn gx_circle(cx: i32, cy: i32, r: i32) -> std::collections::BTreeSet<(i32, i32)> {
    let mut out = std::collections::BTreeSet::new();
    if r == 0 {
        out.insert((cx, cy));
        return out;
    }
    let (mut x, mut y, mut e) = (r, 0, 1 - r);
    while y <= x {
        for (a, b) in [(x, y), (y, x)] {
            for (sa, sb) in [(1, 1), (-1, 1), (1, -1), (-1, -1)] {
                out.insert((cx + sa * a, cy + sb * b));
            }
        }
        y += 1;
        if e < 0 {
            e += 2 * y + 1;
        } else {
            x -= 1;
            e += 2 * (y - x) + 1;
        }
    }
    out
}

/// Default circles: gx_circle's pixels; the cells they are in take the
/// statement's INK (PAPER kept), no other cell changes; COORDS (x + r,
/// y).
#[test]
fn default_circles_are_the_kits() {
    let mut rng = Rng(9);
    for _ in 0..6 {
        let mut src = String::from("CLS\nPRINT AT 3, 3; PAPER 5; \"      \"\nPRINT AT 12, 20; PAPER 2; \"     \"\n");
        let mut want = std::collections::BTreeSet::new();
        let mut last = (0, 0);
        for _ in 0..5 {
            let r = rng.range(0, 60);
            let (x, y) = (rng.range(r, 255 - r), rng.range(r, 191 - r));
            src += &format!("CIRCLE INK 2; {x}, {y}, {r}\n");
            want.extend(gx_circle(x, 191 - y, r));
            last = (x + r, y);
        }
        let z = zxc_run(&src, false, Profile::Release);
        assert!(z.returned);
        let scr = screen(&z.machine);
        assert!(pixels(&scr, 192) == want, "{src}");
        let cells: std::collections::BTreeSet<(i32, i32)> = want.iter().map(|(x, y)| (x / 8, y / 8)).collect();
        for row in 0..24 {
            for col in 0..32 {
                let a = scr[6144 + row * 32 + col];
                let paper = if row == 3 && (3..9).contains(&col) { 5 } else if row == 12 && (20..25).contains(&col) { 2 } else { 7 };
                let ink = if cells.contains(&(col as i32, row as i32)) { 2 } else { 0 };
                assert_eq!(a, paper << 3 | ink, "cell ({row}, {col})\n{src}");
            }
        }
        assert_eq!((z.machine.peek(0x5C7D) as i32, z.machine.peek(0x5C7E) as i32), last);
    }
}

/// --sinclair CIRCLE and DRAW with an angle are the ROM's own: the same
/// screens as the ROM's BASIC (with colours, OVER).
#[test]
fn sinclair_circles_and_arcs_are_the_roms() {
    let mut rng = Rng(21);
    let mut bas = String::from("CLS\n");
    let mut rom = String::from("10 CLS\n");
    let mut ln = 20;
    for k in 0..8 {
        let r = rng.range(1, 40);
        let (x, y) = (rng.range(r, 255 - r), rng.range(r, 175 - r));
        let c = if k % 3 == 0 { "INK 3;OVER 1;" } else { "" };
        bas += &format!("CIRCLE {}{x}, {y}, {r}\n", c.replace(';', "; "));
        rom += &format!("{ln} CIRCLE {c}{x},{y},{r}\n");
        ln += 10;
        let (px, py) = (rng.range(60, 195), rng.range(60, 115));
        let (dx, dy) = (rng.range(-40, 40), rng.range(-40, 40));
        let a = [0.5, 1.0, -1.5, 3.14159, -2.5, 2.0][k % 6];
        bas += &format!("PLOT {px}, {py}: DRAW {}{dx}, {dy}, {a}\n", c.replace(';', "; "));
        rom += &format!("{ln} PLOT {px},{py}: DRAW {c}{dx},{dy},{a}\n");
        ln += 10;
    }
    bas += "POKE 23728, 2\n";
    rom += &format!("{ln} POKE 23728,2\n");
    let z = zxc_run(&bas, true, Profile::Release);
    assert!(z.returned, "{bas}");
    let r = rom::rom_run(&rom, 400_000_000);
    assert_eq!(r.machine.peek(23610), 255, "the ROM stopped with a report:\n{rom}");
    assert!(top(&screen(&z.machine)) == top(&screen(&r.machine)), "{bas}");
}

/// Default arcs: from COORDS to COORDS + (dx, dy), every pixel close to
/// the true arc, the colours kept for every piece.
#[test]
fn default_arcs() {
    for (dx, dy, a) in [(60.0f64, 0.0f64, std::f64::consts::PI), (0.0, -50.0, 1.0), (-40.0, -30.0, -2.0), (30.0, 30.0, 0.3)] {
        let (x0, y0) = (100.0f64, 100.0f64);
        let src = format!("CLS\nPLOT {x0}, {y0}\nDRAW INK 4; {dx}, {dy}, {a}\n");
        let z = zxc_run(&src, false, Profile::Release);
        assert!(z.returned, "{src}");
        let scr = screen(&z.machine);
        assert_eq!((z.machine.peek(0x5C7D) as f64, z.machine.peek(0x5C7E) as f64), (x0 + dx, y0 + dy), "{src}");
        // The circle through both ends turning by a.
        let chord = (dx * dx + dy * dy).sqrt();
        let r = chord / (2.0 * (a / 2.0).sin());
        let (mx, my) = (x0 + dx / 2.0, y0 + dy / 2.0);
        let h = r * (a / 2.0).cos();
        let (cx, cy) = (mx - h * dy / chord, my + h * dx / chord);
        let ps = pixels(&scr, 192);
        assert!(ps.len() as f64 > (a * r).abs() * 0.7, "{} pixels\n{src}", ps.len());
        for (x, row) in &ps {
            let y = 191 - row;
            let d = ((*x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)).sqrt();
            assert!((d - r.abs()).abs() < 1.6, "({x}, {y}) is {d} from ({cx}, {cy}), r {r}\n{src}");
            assert_eq!(scr[6144 + (*row as usize / 8) * 32 + *x as usize / 8] & 7, 4, "INK 4 at ({x}, {y})");
        }
    }
}

/// POINT, ATTR and SCREEN$ (with their includes; --sinclair without);
/// friendly errors without them.
#[test]
fn point_attr_screen() {
    let body = "CLS\nPRINT AT 2, 3; PAPER 2; INK 6; \"A\"; INVERSE 1; \"b\"\nPLOT 17, 150\nPOKE 40000, POINT(17, 150)\nPOKE 40001, POINT(18, 150)\nPOKE 40002, ATTR(2, 3)\nPOKE 40003, CODE SCREEN$(2, 3)\nPOKE 40004, CODE SCREEN$(2, 4)\nPOKE 40005, LEN SCREEN$(2, 5) + 10\n";
    let inc = "#include <point.bas>\n#include <attr.bas>\n#include <screen.bas>\n";
    for (src, sinclair) in [(format!("{inc}{body}"), false), (body.replace("150", "134"), true)] {
        let z = zxc_run(&src, sinclair, Profile::Release);
        assert!(z.returned);
        let got: Vec<u8> = (40000..40006).map(|a| z.machine.peek(a)).collect();
        assert_eq!(got, [1, 0, 0x16, b'A', b'b', 11], "{src}");
    }
    let e = zxc::build_basic(&[SourceFile::new("g.bas", "PRINT POINT(1, 2)\n")], &[], &|_, _| None, &Options::default()).unwrap_err().join("\n");
    assert!(e.contains("POINT(x, y) needs #include <point.bas> first"), "{e}");
    let e = zxc::build_basic(&[SourceFile::new("g.bas", "PLOT BOLD 1; 1, 2\n")], &[], &|_, _| None, &Options::default()).unwrap_err().join("\n");
    assert!(e.contains("BOLD is for PRINT"), "{e}");
    let e = zxc::build_basic(&[SourceFile::new("g.bas", "CIRCLE 1, 2\n")], &[], &|_, _| None, &Options::default()).unwrap_err().join("\n");
    assert!(e.contains("CIRCLE x, y, radius: 2 numbers given"), "{e}");
}

/// The ROM report a run stops with (L at ERROR-3, $0055), if any. (The
/// headless session calls the program from the editor, whose error
/// handler would swallow the report.)
fn report(b: &zxc::Build) -> Option<u8> {
    let mut s = Session::new(b, None, false);
    while !s.done() && s.tstates < 20_000_000 {
        if s.pc() == 0x0055 {
            return Some(s.regs().hl as u8);
        }
        s.step();
    }
    None
}

/// Off the screen: report B (Integer out of range), the default drawing
/// nothing, --sinclair's DRAW stopping at the edge as the ROM's.
#[test]
fn out_of_range_is_report_b() {
    for (src, sinclair) in [
        ("PLOT 10, 192\nPOKE 40000, 1\n", false),
        ("PLOT 10, 176\nPOKE 40000, 1\n", true),
        ("PLOT 250, 100: DRAW 10, 0\nPOKE 40000, 1\n", false),
        ("CIRCLE 10, 100, 11\nPOKE 40000, 1\n", false),
        ("PLOT -1, 0\nPOKE 40000, 1\n", false),
    ] {
        let b = build(src, sinclair, Profile::Release);
        assert_eq!(report(&b), Some(10), "{src}");
    }
    // Nothing of the default DRAW; --sinclair's as far as the ROM's.
    let z = zxc_run("PLOT 250, 100: DRAW 10, 3\n", false, Profile::Release);
    assert_eq!(pixels(&screen(&z.machine), 176).len(), 1);
    let z = zxc_run("PLOT 250, 84: DRAW 10, 3\n", true, Profile::Release);
    let r = rom::rom_run("10 PLOT 250,84: DRAW 10,3\n", 50_000_000);
    assert_eq!(r.machine.peek(23610), 10);
    assert_eq!(pixels(&screen(&z.machine), 176), pixels(&screen(&r.machine), 176));
    assert_eq!(z.machine.peek(0x5C7D), r.machine.peek(0x5C7D));
}

const STYLES: &str = "DIM i AS UByte\nCLS\nFOR i = 32 TO 127\n    PRINT CHR$(i);\nNEXT i\nPRINT AT 4, 0;\nFOR i = 32 TO 127\n    PRINT BOLD 1; CHR$(i);\nNEXT i\n\
PRINT AT 8, 0;\nFOR i = 32 TO 127\n    PRINT ITALIC 1; CHR$(i);\nNEXT i\nPRINT AT 12, 0;\nFOR i = 32 TO 127\n    PRINT BOLD 1; ITALIC 1; INK 2; CHR$(i);\nNEXT i\n\
BOLD 1\nPRINT AT 16, 0; \"AB\"; BOLD 0; \"AB\"\nPRINT AT 17, 0; \"AB\"\nBOLD 0\nITALIC 1\nPRINT AT 18, 0; \"AB\"; ITALIC 0; \"AB\"\nPRINT AT 19, 0; \"AB\"\n";

/// BOLD and ITALIC (items and statements): zxbc's pixels. BOLD ORs each
/// line with itself rotated left; ITALIC shifts lines 0-2 right and 5-7
/// left; both: ITALIC of BOLD. Against that model, and zxbc's own screen
/// when zxbc is installed.
#[test]
fn bold_and_italic() {
    let z = zxc_run(STYLES, false, Profile::Release);
    assert!(z.returned);
    let scr = screen(&z.machine);
    let cell = |r: usize, c: usize| -> Vec<u8> { (0..8).map(|l| scr[zx_gfx_addr(c as u8 * 8, (r * 8 + l) as u8)]).collect() };
    let bold = |v: &[u8]| -> Vec<u8> { v.iter().map(|x| x | x.rotate_left(1)).collect() };
    let italic = |v: &[u8]| -> Vec<u8> { v.iter().enumerate().map(|(l, x)| if l < 3 { x >> 1 } else if l < 5 { *x } else { x << 1 }).collect() };
    for k in 0..96 {
        let (r, c) = (k / 32, k % 32);
        let p = cell(r, c);
        assert_eq!(cell(4 + r, c), bold(&p), "BOLD {}", k + 32);
        assert_eq!(cell(8 + r, c), italic(&p), "ITALIC {}", k + 32);
        assert_eq!(cell(12 + r, c), italic(&bold(&p)), "BOLD ITALIC {}", k + 32);
    }
    let big_a = cell(1, 1); // 'A' (65 = 32 + 33)
    assert_eq!(cell(16, 0), bold(&big_a));
    assert_eq!(cell(16, 2), big_a);
    assert_eq!(cell(17, 0), bold(&big_a), "a PRINT item's BOLD 0 is temporary: the statement's BOLD 1 holds");
    assert_eq!(cell(18, 0), italic(&big_a));
    assert_eq!(cell(18, 2), big_a);
    assert_eq!(cell(19, 0), italic(&big_a), "ITALIC 1 (statement) is permanent");
    if let Some(zb) = zxbc_screen(STYLES) {
        assert!(zb[..6912] == scr[..], "differs from zxbc's screen");
    }
}

/// Against zxbc (when installed): lines, circles and arcs on 192 lines.
/// Every pixel where the screens differ is next to one of the other's
/// (the algorithms pick other pixels at ties: a one-pixel shift), and
/// the attributes differ only where zxbc overwrote a cell's paper (it
/// writes the whole attribute; zxc keeps the ROM's rule).
#[test]
fn differences_from_zxbc_are_one_pixel() {
    let mut rng = Rng(17);
    let mut src = String::from("CLS\nPRINT AT 5, 5; PAPER 6; \"    \"\n");
    for _ in 0..30 {
        let (x0, y0) = (rng.range(0, 255), rng.range(0, 191));
        let (x1, y1) = (rng.range((x0 - 60).max(0), (x0 + 60).min(255)), rng.range((y0 - 60).max(0), (y0 + 60).min(191)));
        src += &format!("PLOT INK 1; {x0}, {y0}: DRAW INK 1; {}, {}\n", x1 - x0, y1 - y0);
    }
    for _ in 0..6 {
        let r = rng.range(1, 50);
        src += &format!("CIRCLE INK 1; {}, {}, {r}\n", rng.range(r, 255 - r), rng.range(r, 191 - r));
    }
    src += "PLOT 60, 100: DRAW INK 1; 80, 0, 2\nPLOT 40, 40: DRAW INK 1; 50, 60, -1\n";
    let Some(zb) = zxbc_screen(&src) else {
        eprintln!("zxbc not installed: skipped");
        return;
    };
    let z = zxc_run(&src, false, Profile::Release);
    assert!(z.returned);
    let zs = screen(&z.machine);
    let (a, b) = (pixels(&zs, 192), pixels(&zb, 192));
    let near = |p: &(i32, i32), set: &std::collections::BTreeSet<(i32, i32)>| (-1..=1).any(|dx| (-1..=1).any(|dy| set.contains(&(p.0 + dx, p.1 + dy))));
    let only_a: Vec<_> = a.difference(&b).collect();
    let only_b: Vec<_> = b.difference(&a).collect();
    let far: Vec<_> = only_a.iter().filter(|p| !near(p, &b)).chain(only_b.iter().filter(|p| !near(p, &a))).collect();
    assert!(far.is_empty(), "pixels not explained by a one-pixel shift: {far:?}\n{src}");
    eprintln!("{} pixels: {} only zxc's, {} only zxbc's (one-pixel shifts)", a.len(), only_a.len(), only_b.len());
    // Cells with a shifted pixel may be touched by one only.
    let shifted: std::collections::BTreeSet<usize> = only_a.iter().chain(&only_b).map(|(x, y)| (*y as usize / 8) * 32 + *x as usize / 8).collect();
    for k in 0..768 {
        let (x, y) = (zs[6144 + k], zb[6144 + k]);
        // INK 1 both; zxbc's paper is the permanent one (7), zxc's the cell's.
        assert!(x & 7 == y & 7 || shifted.contains(&k), "cell {k}: ink {} against zxbc's {}", x & 7, y & 7);
        if x != y && !shifted.contains(&k) {
            assert!(x & 0x38 == 0x30 && y & 0x38 == 0x38, "cell {k}: {x:02X} against zxbc's {y:02X}");
        }
    }
}

/// Probe: ZXC_GFX_PROBE=dir with dir/N.bas (zxbc) and dir/N.rom (a
/// Sinclair listing) writes dir/N.zxbc.scr and dir/N.rom.scr.
#[test]
#[ignore = "a tool: dumps screens for analysis"]
fn probe() {
    let m = zxc::run::booted();
    for (a, n) in [(0x2320u16, 16u16), (0x2382, 24), (0x22DC, 12), (0x24B7, 8)] {
        eprintln!("{a:04X}: {:02X?}", (a..a + n).map(|x| m.peek(x)).collect::<Vec<_>>());
    }
    let Some(dir) = std::env::var_os("ZXC_GFX_PROBE") else { return };
    let dir = std::path::PathBuf::from(dir);
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        match p.extension().and_then(|x| x.to_str()) {
            Some("bas") => {
                if let Some(s) = zxbc_screen(&text) {
                    std::fs::write(p.with_extension("zxbc.scr"), s).unwrap();
                }
            }
            Some("rom") => {
                let r = rom::rom_run(&text, 400_000_000);
                let mut s = screen(&r.machine);
                s.extend((0x5C00u16..0x5D00).map(|a| r.machine.peek(a)));
                s.extend_from_slice(&r.t.to_le_bytes());
                std::fs::write(p.with_extension("rom.scr"), s).unwrap();
            }
            _ => {}
        }
    }
}
