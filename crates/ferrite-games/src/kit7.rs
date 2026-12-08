//! Kit 7 (flight simulation, docs/kit2/FLIGHT.md §4) test support and
//! exact models: [`solid`] is games/kit/solid.asm's twin (`sd_horizon`,
//! `sd_poly`, `sd_mark`) and cells.asm's `sd_cpoly`, equal byte for byte; [`Flight`] is the f64
//! model of flight.asm's equations (stall speed, glide, turns), against
//! which the fixed-point step is checked within 5 %.

/// The solid view's model. The roll tables (1/sin, cos/sin, 8.8) and the
/// masks come from the Z80 after `sd_init`; the screen is a 6144-byte
/// bitmap in the Spectrum's layout.
pub mod solid {
    /// A Spectrum bitmap's offset of (byte column, pixel row).
    pub fn offset(col: usize, y: usize) -> usize {
        ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub struct Hz {
        pub roll: u8,
        pub cy: i16,
        pub flags: u8,
        pub sky: u8,
        pub ground: u8,
        pub bands: [(u8, u8); 5],
        pub nbands: u8,
    }

    impl Hz {
        /// The sd_hz record's bytes.
        pub fn bytes(&self) -> Vec<u8> {
            let mut b = vec![self.roll, self.cy as u8, (self.cy >> 8) as u8, self.flags, self.sky, self.ground, self.nbands];
            for (d, p) in self.bands {
                b.push(d);
                b.push(p);
            }
            b
        }
    }

    /// One row's content: a pattern, or splits (x, the byte left of it).
    #[derive(Clone, Debug, PartialEq)]
    enum Row {
        One(u8, u8),
        Split(u8, Vec<(u8, u8)>),
    }

    #[derive(Clone)]
    pub struct Solid {
        pub csc: [u16; 65],
        pub cot: [u16; 65],
        pub pat: [[u8; 8]; 16],
        pub c0: u8,
        pub y0: u8,
        pub nc: u8,
        pub nr: u8,
        /// What each screen shows, per row ($FE: draw again, $FF: splits).
        pub sig: [[u8; 128]; 2],
        pub written: u8,
        /// The last sd_horizon's rows (content, splits), for debugging.
        pub last: Vec<String>,
    }

    const MASK: [u8; 8] = [0x00, 0x80, 0xC0, 0xE0, 0xF0, 0xF8, 0xFC, 0xFE];

    fn neg24(v: i32) -> i32 {
        wrap24(-v)
    }
    fn wrap24(v: i32) -> i32 {
        (v << 8) >> 8
    }

    impl Solid {
        pub fn new(csc: [u16; 65], cot: [u16; 65]) -> Solid {
            Solid { csc, cot, pat: [[0; 8]; 16], c0: 0, y0: 0, nc: 32, nr: 128, sig: [[0xFE; 128]; 2], written: 0, last: Vec::new() }
        }

        pub fn view(&mut self, c0: u8, y0: u8, nc: u8, nr: u8) {
            (self.c0, self.y0, self.nc, self.nr) = (c0, y0, nc, nr);
            self.sig = [[0xFE; 128]; 2];
        }

        fn w1(&self) -> u8 {
            (self.nc as u32 * 8 - 1) as u8
        }

        /// The rows in descending address order (r = y - y0).
        pub fn order(&self) -> Vec<u8> {
            let mut v = Vec::new();
            for c in (0..=191u32).rev() {
                let y = (c & 0xC0) | ((c & 7) << 3) | ((c >> 3) & 7);
                let r = y as i32 - self.y0 as i32;
                if r >= 0 && r < self.nr as i32 {
                    v.push(r as u8);
                }
            }
            v
        }

        fn byte(&self, p: u8, r: u8) -> u8 {
            self.pat[(p & 15) as usize][((self.y0 as u32 + r as u32) & 7) as usize]
        }

        /// sd_horizon on screen `scr` (0 or 1) of `mem` (a 6144-byte bitmap).
        pub fn horizon(&mut self, hz: &Hz, scr: usize, mem: &mut [u8]) {
            let nb = (hz.nbands.min(5) + 1) as usize;
            let mut reg = [0u8; 7];
            let mut b = [0u8; 6];
            reg[0] = hz.sky;
            reg[1] = hz.ground;
            for k in 1..nb {
                b[k] = hz.bands[k - 1].0;
                reg[k + 1] = hz.bands[k - 1].1;
            }
            if hz.flags & 2 != 0 {
                self.sig[scr] = [0xFE; 128];
            }
            let cy = (hz.cy as i32).clamp(-7680, 7680);
            let nr = self.nr as i32;
            let mut rows: Vec<Row> = vec![Row::One(0, 0); self.nr as usize];
            let put = |s: &Solid, rows: &mut Vec<Row>, r: usize, c: usize| {
                let p = reg[c] & 15;
                rows[r] = Row::One(p, s.byte(p, r as u8));
            };
            if hz.roll == 0 || hz.roll == 128 {
                let ceil = (cy + 15) >> 4;
                if hz.roll == 0 {
                    let t = (nr >> 1) + ceil;
                    let mut c = 0;
                    for r in 0..nr {
                        while c < nb {
                            let v = (t + b[c] as i32) as i16 as i32;
                            if v < 0 || (v <= 255 && r >= v) {
                                c += 1;
                            } else {
                                break;
                            }
                        }
                        put(self, &mut rows, r as usize, c);
                    }
                } else {
                    let t = (nr >> 1) - ceil;
                    let mut c = 0;
                    for r in (0..nr).rev() {
                        while c < nb {
                            let v = (t - b[c] as i32) as i16 as i32;
                            if v < 0 {
                                break;
                            }
                            if v > 255 || v >= r {
                                c += 1;
                            } else {
                                break;
                            }
                        }
                        put(self, &mut rows, r as usize, c);
                    }
                }
            } else {
                let roll = hz.roll;
                let q = (roll & 63) as usize;
                let idx = if roll & 0x40 != 0 { 64 - q } else { q };
                let csc = self.csc[idx] as i32;
                let mut cot = self.cot[idx] as i16 as i32;
                if roll & 0x40 != 0 {
                    cot = (-cot) as i16 as i32;
                }
                let sgn = (roll >> 7) as i32;
                let w1 = self.w1() as i32;
                let mut dk = [0i32; 6];
                let mut tl = [0i32; 6];
                let mut tr = [0i32; 6];
                for k in 0..nb {
                    let prod = b[k] as i32 * csc;
                    let mut d = prod >> 8;
                    if (d >> 8) >= 0x7D {
                        d = 32000;
                    }
                    dk[k] = d;
                    tl[k] = (-d) as i16 as i32;
                    tr[k] = if sgn == 0 { (tl[k] + w1) as i16 as i32 } else { (tl[k] - w1) as i16 as i32 };
                }
                let mag = cy.unsigned_abs() as u64;
                let neg = (sgn != 0) ^ (cy < 0);
                let p = ((mag * csc as u64) >> 4) as i32 & 0xFF_FFFF;
                let mut t1 = wrap24(p);
                if neg {
                    t1 = neg24(t1);
                }
                let cm = (cot as i16).unsigned_abs() as i32;
                let mut t2 = wrap24((cm * (self.nr as i32 >> 1)) & 0xFF_FFFF);
                if cot < 0 {
                    t2 = neg24(t2);
                }
                let mut x = wrap24(t1 + t2);
                x = wrap24(x + ((self.nc as i32 * 4) << 8));
                let mut w = if sgn != 0 { neg24(x) } else { x };
                let mut step = cot;
                if sgn == 0 {
                    step = neg24(step);
                }
                let wint = |w: i32| ((w >> 8) as i16) as i32;
                let count = |w: i32, t: &[i32; 6]| {
                    let mut n = 0;
                    while n < nb && wint(w) <= t[n] {
                        n += 1;
                    }
                    n
                };
                let mut lo = count(w, &tl);
                let mut hi = count(w, &tr);
                for r in 0..self.nr as usize {
                    if step < 0 {
                        while lo < nb && wint(w) <= tl[lo] {
                            lo += 1;
                        }
                        while hi < nb && wint(w) <= tr[hi] {
                            hi += 1;
                        }
                    } else {
                        while lo > 0 && wint(w) > tl[lo - 1] {
                            lo -= 1;
                        }
                        while hi > 0 && wint(w) > tr[hi - 1] {
                            hi -= 1;
                        }
                    }
                    if lo == hi {
                        put(self, &mut rows, r, lo);
                    } else {
                        let right = self.byte(reg[hi], r as u8);
                        let wl = (wint(w) & 255) as u8;
                        let mut sp = Vec::new();
                        if sgn == 0 {
                            let mut c = hi;
                            while c != lo {
                                c -= 1;
                                let x = (dk[c] as u8).wrapping_add(wl);
                                sp.push((x, self.byte(reg[c], r as u8)));
                                if sp.len() == 3 {
                                    break;
                                }
                            }
                        } else {
                            let mut c = hi;
                            while c != lo {
                                let x = 1u8.wrapping_sub(wl).wrapping_sub(dk[c] as u8);
                                sp.push((x, self.byte(reg[c + 1], r as u8)));
                                c += 1;
                                if sp.len() == 3 {
                                    break;
                                }
                            }
                        }
                        rows[r] = Row::Split(right, sp);
                    }
                    w = wrap24(w + step);
                }
            }
            self.last = rows.iter().map(|r| format!("{r:?}")).collect();
            // pass 2
            self.written = 0;
            for r in self.order() {
                let row = &rows[r as usize];
                let content = match row {
                    Row::One(p, _) => *p,
                    Row::Split(_, s) => 0x80 | s.len() as u8,
                };
                if content == self.sig[scr][r as usize] {
                    continue;
                }
                self.sig[scr][r as usize] = if content & 0x80 != 0 { 0xFF } else { content };
                self.written += 1;
                let y = self.y0 as usize + r as usize;
                let nc = self.nc as usize;
                let mut buf = vec![0u8; nc];
                for (i, c) in buf.iter_mut().enumerate() {
                    *c = mem[offset(self.c0 as usize + i, y)];
                }
                match row {
                    Row::One(_, byte) => buf.iter_mut().for_each(|c| *c = *byte),
                    Row::Split(right, splits) => write_mixed(&mut buf, *right, splits),
                }
                for (i, c) in buf.iter().enumerate() {
                    mem[offset(self.c0 as usize + i, y)] = *c;
                }
            }
        }

        /// sd_mark: rows y0..=y1 (screen rows) on screen `scr` drawn again.
        pub fn mark(&mut self, scr: usize, y0: u8, y1: u8) {
            let r0 = y0.saturating_sub(self.y0);
            if y1 < self.y0 {
                return;
            }
            let r1 = (y1 - self.y0).min(self.nr - 1);
            if r1 < r0 {
                return;
            }
            for r in r0..=r1 {
                self.sig[scr][r as usize] = 0xFE;
            }
        }

        /// sd_poly's rows and spans: the first and last row (y, clipped to
        /// the view's rows) and each view row's XL, XR (unclipped; none:
        /// XL > XR); None if no row is in the view.
        #[allow(clippy::type_complexity)]
        pub fn spans(&self, n: u8, xy: &[(i16, i16)]) -> Option<(i32, i32, Vec<i32>, Vec<i32>)> {
            if !(3..=8).contains(&n) {
                return None;
            }
            let v = &xy[..n as usize];
            let mut top = v.iter().map(|p| p.1).min().unwrap() as i32;
            let mut bot = v.iter().map(|p| p.1).max().unwrap() as i32;
            let y0 = self.y0 as i32;
            if top < y0 {
                top = y0;
            }
            let last = (self.nr as i32 + y0 - 1) & 255;
            if last < bot {
                bot = last;
            }
            if bot < top {
                return None;
            }
            let mut xl = vec![0x7FFFi32; 128];
            let mut xr = vec![-0x8000i32; 128];
            for i in 0..n as usize {
                let (mut a, mut b) = (v[i], v[(i + 1) % n as usize]);
                if a.1 == b.1 {
                    continue;
                }
                if a.1 > b.1 {
                    std::mem::swap(&mut a, &mut b);
                }
                let ys = (a.1 as i32).max(top);
                let ye = (b.1 as i32).min(bot);
                if ye < ys {
                    continue;
                }
                let dy = (b.1 as i32 - a.1 as i32) as u32;
                let dx = b.0 as i32 - a.0 as i32;
                let dxs = dx as i16;
                let adx = (dxs as i32).unsigned_abs() & 0xFFFF;
                let mut step = ((adx as u64) << 16) / dy as u64;
                if dxs < 0 {
                    step = (step as u32).wrapping_neg() as u64;
                }
                let k = (ys - a.1 as i32) as u32;
                let q = ((adx as u64 * k as u64) / dy as u64) as u16;
                let mut qs = q as i16;
                if dxs < 0 {
                    qs = qs.wrapping_neg();
                }
                let xs = (a.0).wrapping_add(qs);
                let mut acc: u32 = ((xs as u16 as u32) << 16) | 0x8000;
                let r0 = ((ys - y0) & 255) as usize;
                let rows = ((ye - ys + 1) & 255) as usize;
                for r in r0..r0 + rows {
                    let x = (acc >> 16) as u16 as i16 as i32;
                    if x < xl[r] {
                        xl[r] = x;
                    }
                    if xr[r] < x {
                        xr[r] = x;
                    }
                    acc = acc.wrapping_add(step as u32);
                }
            }
            Some((top, bot, xl, xr))
        }

        /// sd_poly on screen `scr`; true if drawn.
        pub fn poly(&mut self, n: u8, pattern: u8, xy: &[(i16, i16)], scr: usize, mem: &mut [u8]) -> bool {
            let Some((top, bot, xl, xr)) = self.spans(n, xy) else {
                return false;
            };
            let y0 = self.y0 as i32;
            let r0 = (top - y0) as usize;
            let cnt = (bot - top + 1) as usize;
            self.mark(scr, top as u8, bot as u8);
            let left = self.c0 as i32 * 8;
            let right = left + self.w1() as i32;
            for i in 0..cnt {
                let r = r0 + i;
                let y = top as usize + i;
                let x0 = xl[r].max(left);
                let x1 = xr[r].min(right);
                if x1 < x0 {
                    continue;
                }
                let pb = self.pat[(pattern & 15) as usize][y & 7];
                for x in x0..=x1 {
                    let o = offset(x as usize >> 3, y);
                    let m = 0x80u8 >> (x & 7);
                    mem[o] = (mem[o] & !m) | (pb & m);
                }
            }
            true
        }

        /// sd_cpoly (games/kit/cells.asm): the polygon's pixels are sd_poly's
        /// spans clipped to the view; a cell covered whole gets `colour`;
        /// one covered in part gets the pixels, ink the polygon's colour
        /// and paper the colour behind (of three, the two that cover most;
        /// the polygon's dropped: the cell unchanged). `attrs` is the
        /// 768-byte attribute area, `pix` the 6144-byte bitmap.
        pub fn cpoly(&self, n: u8, xy: &[(i16, i16)], colour: u8, attrs: &mut [u8], pix: &mut [u8]) -> bool {
            let Some((top, bot, xl, xr)) = self.spans(n, xy) else {
                return false;
            };
            let y0 = self.y0 as i32;
            let left = self.c0 as i32 * 8;
            let right = left + self.w1() as i32;
            let (r0, r1) = (top - y0, bot - y0);
            let (cn, br) = (colour & 7, colour & 0x40);
            for k in (r0 >> 3)..=(r1 >> 3) {
                let mut ab = [(255i32, 0i32); 8];
                for (i, l) in ab.iter_mut().enumerate() {
                    let r = k * 8 + i as i32;
                    if r < r0 || r > r1 {
                        continue;
                    }
                    let (a, b) = (xl[r as usize].max(left), xr[r as usize].min(right));
                    if a <= b {
                        *l = (a, b);
                    }
                }
                let y = (y0 + 8 * k) as usize;
                for c in 0..32i32 {
                    let m: Vec<u8> = ab
                        .iter()
                        .map(|&(a, b)| {
                            let (lo, hi) = (a.max(8 * c), b.min(8 * c + 7));
                            if lo > hi {
                                0
                            } else {
                                ((0xFFu32 >> (lo - 8 * c)) & (0xFF00u32 >> (hi - 8 * c + 1))) as u8
                            }
                        })
                        .collect();
                    let ai = (y >> 3) * 32 + c as usize;
                    if m.iter().all(|b| *b == 0xFF) {
                        attrs[ai] = colour;
                        continue;
                    }
                    if m.iter().all(|b| *b == 0) {
                        continue;
                    }
                    let po: Vec<usize> = (0..8).map(|i| offset(c as usize, y + i)).collect();
                    let oa = attrs[ai];
                    let (ci, cp) = (oa & 7, (oa >> 3) & 7);
                    if ci == cp {
                        attrs[ai] = br | cp << 3 | cn;
                        po.iter().zip(&m).for_each(|(o, b)| pix[*o] = *b);
                    } else if cn == ci {
                        attrs[ai] = br | (oa & 0x3F);
                        po.iter().zip(&m).for_each(|(o, b)| pix[*o] |= *b);
                    } else if cn == cp {
                        attrs[ai] = br | (oa & 0x3F);
                        po.iter().zip(&m).for_each(|(o, b)| pix[*o] &= !*b);
                    } else {
                        let nn: u32 = m.iter().map(|b| b.count_ones()).sum();
                        let ni: u32 = po.iter().zip(&m).map(|(o, b)| (pix[*o] & !*b).count_ones()).sum();
                        let np = 64 - nn - ni;
                        if nn < ni && nn < np {
                            continue;
                        }
                        let paper = if ni <= np { cp } else { ci };
                        attrs[ai] = br | paper << 3 | cn;
                        po.iter().zip(&m).for_each(|(o, b)| pix[*o] = *b);
                    }
                }
            }
            true
        }
    }

    /// The writer of a row with splits (view-relative bytes): runs of the
    /// current byte right to left, each split's byte with the byte left
    /// of it.
    fn write_mixed(row: &mut [u8], right: u8, splits: &[(u8, u8)]) {
        let mut col = row.len();
        let mut cur = right;
        let run = |row: &mut [u8], col: &mut usize, cur: u8, words: usize| {
            for _ in 0..2 * words {
                *col -= 1;
                row[*col] = cur;
            }
        };
        for &(x, left) in splits {
            if col == 0 {
                return;
            }
            let mut bx = (x >> 3) as usize;
            if col - 1 < bx {
                bx = col - 1;
            }
            let words = (col - bx) >> 1;
            if words > 0 {
                run(row, &mut col, cur, words);
            }
            let split = cur ^ ((cur ^ left) & MASK[(x & 7) as usize]);
            if bx == 0 {
                row[0] = split;
                return;
            }
            row[bx] = split;
            row[bx - 1] = left;
            col = bx - 1;
            cur = left;
        }
        let words = col >> 1;
        run(row, &mut col, cur, words);
        if col != 0 {
            row[0] = cur;
        }
    }
}
