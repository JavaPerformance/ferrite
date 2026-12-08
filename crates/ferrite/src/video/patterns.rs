//! Test patterns for the display (`--pattern NAME`, the display goldens):
//! 352x296 frames of 0xFFRRGGBB in the Spectrum's palette. Some move or
//! alternate, so each is a function of the frame number.

const W: usize = zx::SCREEN_WIDTH;
const H: usize = zx::SCREEN_HEIGHT;
const NORMAL: [u32; 8] = [0x000000, 0x0000D7, 0xD70000, 0xD700D7, 0x00D700, 0x00D7D7, 0xD7D700, 0xD7D7D7];
const BRIGHT: [u32; 8] = [0x000000, 0x0000FF, 0xFF0000, 0xFF00FF, 0x00FF00, 0x00FFFF, 0xFFFF00, 0xFFFFFF];

/// Names and one-line descriptions, for `--help` and errors.
pub const NAMES: [(&str, &str); 10] = [
    ("bars", "colour bars, a one-pixel checkerboard and one-pixel lines (the --test-pattern picture)"),
    ("dither", "one-pixel checkerboards and two-pixel stripes in colour pairs (composite cross-colour)"),
    ("gigascreen", "two frames alternating so their mean gives in-between colours (flicker blending)"),
    ("cycle3", "red, green and blue cycling every frame (three-frame colour tricks)"),
    ("sprite", "a 16x16 sprite moving 2 pixels a frame over black (blending must not smear it)"),
    ("scroll", "a smooth scroll, 1 pixel a frame"),
    ("flash", "black with one white frame (frame 4) in a box (persistence decay)"),
    ("flat", "a flat mid-grey field (mask and scanline brightness)"),
    ("lines", "every line red, green or blue in turn at half level (the light of each scanline)"),
    ("ink", "blue ink on black paper: squares (normal and bright) and strokes 1 and 2 pixels wide (RF legibility)"),
];

fn rgb(c: u32) -> u32 {
    0xFF00_0000 | c
}

/// Frame `frame` of pattern `name`, or `None` for an unknown name.
pub fn pattern(name: &str, frame: u64) -> Option<Vec<u32>> {
    let mut px = vec![rgb(0); W * H];
    let mut set = |x: usize, y: usize, c: u32| {
        if x < W && y < H {
            px[y * W + x] = rgb(c);
        }
    };
    match name {
        "bars" => return Some(crate::screenshot::test_pattern()),
        "dither" => {
            // Rows of pairs: a one-pixel checkerboard on the left half,
            // two-pixel stripes on the right, then a plain band of each colour.
            let pairs = [
                (BRIGHT[7], BRIGHT[0]),
                (BRIGHT[1], BRIGHT[6]),
                (BRIGHT[2], BRIGHT[5]),
                (NORMAL[4], NORMAL[3]),
                (NORMAL[7], NORMAL[1]),
                (BRIGHT[6], BRIGHT[2]),
            ];
            for y in 0..H {
                let band = (y * pairs.len() / H).min(pairs.len() - 1);
                let (a, b) = pairs[band];
                for x in 0..W {
                    let c = if x < W * 2 / 5 {
                        if (x + y) % 2 == 0 { a } else { b }
                    } else if x < W * 4 / 5 {
                        if (x / 2) % 2 == 0 { a } else { b }
                    } else if x < W * 9 / 10 {
                        a
                    } else {
                        b
                    };
                    set(x, y, c);
                }
            }
        }
        "gigascreen" => {
            // 8 x 4 cells: each mixes two of the 15 Spectrum colours.
            for y in 0..H {
                for x in 0..W {
                    let (cx, cy) = (x * 8 / W, y * 4 / H);
                    let a = if cy < 2 { NORMAL[cx] } else { BRIGHT[cx] };
                    let b = [BRIGHT[7], BRIGHT[0], BRIGHT[(cx + 3) % 8], NORMAL[(cx + 5) % 8]][cy];
                    set(x, y, if frame % 2 == 0 { a } else { b });
                }
            }
        }
        "cycle3" => {
            let c = [BRIGHT[2], BRIGHT[4], BRIGHT[1]][(frame % 3) as usize];
            for y in 48..H - 48 {
                for x in 48..W - 48 {
                    set(x, y, c);
                }
            }
        }
        "sprite" => {
            let x0 = 48 + (frame as usize * 2) % (W - 96 - 16);
            for y in 0..16 {
                for x in 0..16 {
                    // A ring with a solid centre: edges in both directions.
                    let (dx, dy) = (x as i32 * 2 - 15, y as i32 * 2 - 15);
                    let r = dx * dx + dy * dy;
                    if r < 225 && !(100..144).contains(&r) {
                        set(x0 + x, 140 + y, BRIGHT[7]);
                    }
                }
            }
        }
        "scroll" => {
            let off = frame as usize;
            for y in 0..H {
                for x in 0..W {
                    let u = x + off;
                    let c = if (y / 8) % 2 == 0 {
                        NORMAL[(u / 16) % 8]
                    } else if (u / 4 + y / 4) % 2 == 0 {
                        BRIGHT[7]
                    } else {
                        BRIGHT[1]
                    };
                    set(x, y, c);
                }
            }
        }
        "flash" => {
            if frame == 4 {
                for y in 100..196 {
                    for x in 128..224 {
                        set(x, y, BRIGHT[7]);
                    }
                }
            }
        }
        "lines" => {
            for y in 0..H {
                for x in 0..W {
                    set(x, y, [0x800000, 0x008000, 0x000080][y % 3]);
                }
            }
        }
        "ink" => {
            // Squares of normal and bright blue; vertical strokes 1 and 2
            // pixels wide (7 pixels apart); horizontal strokes 1 and 2
            // lines tall (the strokes of the ROM font).
            for y in 48..144 {
                for x in 48..176 {
                    set(x, y, NORMAL[1]);
                }
                for x in 200..304 {
                    let k = (x - 200) % 16;
                    if k == 0 || k == 8 || k == 9 {
                        set(x, y, NORMAL[1]);
                    }
                }
            }
            for y in 168..264 {
                for x in 48..176 {
                    set(x, y, BRIGHT[1]);
                }
                let k = (y - 168) % 16;
                if k == 0 || k == 8 || k == 9 {
                    for x in 200..304 {
                        set(x, y, NORMAL[1]);
                    }
                }
            }
        }
        "flat" => {
            for y in 0..H {
                for x in 0..W {
                    set(x, y, 0x808080);
                }
            }
        }
        _ => return None,
    }
    Some(px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_is_a_full_frame() {
        for (name, _) in NAMES {
            for f in 0..4 {
                let p = pattern(name, f).unwrap();
                assert_eq!(p.len(), W * H, "{name}");
                assert!(p.iter().all(|&c| c >> 24 == 0xFF), "{name} is opaque");
            }
        }
        assert!(pattern("nope", 0).is_none());
        // The alternating patterns alternate; the static ones do not.
        assert_ne!(pattern("gigascreen", 0), pattern("gigascreen", 1));
        assert_eq!(pattern("gigascreen", 0), pattern("gigascreen", 2));
        assert_eq!(pattern("cycle3", 1), pattern("cycle3", 4));
        assert_eq!(pattern("bars", 0), pattern("bars", 7));
    }
}
