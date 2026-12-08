//! PLOT, DRAW, CIRCLE, POINT, ATTR and SCREEN$ as the ROM does them. The
//! arc and circle parameters are computed with the ROM's own calculator
//! code (run by `romfp::Calc` from the ROM image), so the pixels match.

use crate::romfp::{self, Calc, Fp};
use crate::rt::{find_int1, stk_to_a, E_INT_RANGE};
use crate::screen::*;

pub type R<T> = Result<T, u8>;

/// PIXEL-ADD: (display address, x mod 8) or report B.
fn pixel_add(x: u8, y: u8) -> R<(u16, u8)> {
    let b = 175u8.checked_sub(y).ok_or(E_INT_RANGE)?;
    let b = b as u16;
    let x16 = x as u16;
    let addr = 0x4000 | ((b & 0xC0) << 5) | ((b & 0x07) << 8) | ((b & 0x38) << 2) | (x16 >> 3);
    Ok((addr, x & 7))
}

impl Screen {
    /// PLOT-SUB: plot (x, y) using OVER/INVERSE, set COORDS and the
    /// attribute.
    pub fn plot_sub(&mut self, x: u8, y: u8) -> R<()> {
        self.mem.w(COORDS, x);
        self.mem.w(COORDS + 1, y);
        let (hl, bit) = pixel_add(x, y)?;
        let mask: u8 = !(0x80u8 >> bit);
        let mut a = self.mem.r(hl);
        let pf = self.mem.r(P_FLAG);
        if pf & 1 == 0 {
            a &= mask;
        }
        if pf & 4 == 0 {
            a = !(a ^ mask);
        }
        self.mem.w(hl, a);
        self.po_attr(hl);
        Ok(())
    }

    /// The PLOT command (after the colour items).
    pub fn plot(&mut self, x: f64, y: f64) -> R<()> {
        let (yy, _) = stk_to_a(y)?;
        let (xx, _) = stk_to_a(x)?;
        self.plot_sub(xx, yy)?;
        self.temps();
        Ok(())
    }

    /// POINT (x, y).
    pub fn point(&self, x: f64, y: f64) -> R<f64> {
        let (yy, _) = stk_to_a(y)?;
        let (xx, _) = stk_to_a(x)?;
        let (hl, bit) = pixel_add(xx, yy)?;
        let v = self.mem.r(hl);
        Ok(((v >> (7 - bit)) & 1) as f64)
    }

    /// ATTR (line, column).
    pub fn attr(&self, line: f64, col: f64) -> R<f64> {
        let (b, _) = stk_to_a(col)?;
        let (c, _) = stk_to_a(line)?;
        // S-ATTR-S: no range check beyond 0..255
        let r = c.rotate_right(3);
        let l = (r & 0xE0) ^ b;
        let h = (r & 0x03) ^ 0x58;
        Ok(self.mem.r((h as u16) << 8 | l as u16) as f64)
    }

    /// SCREEN$ (line, column): the character from CHARS (32-127) or "".
    pub fn screen_s(&self, line: f64, col: f64) -> R<Vec<u8>> {
        let (c, _) = stk_to_a(col)?;
        let (l, _) = stk_to_a(line)?;
        let base = self.mem.r16(CHARS).wrapping_add(0x100);
        let e = ((l.rotate_right(3) & 0xE0) ^ c) as u16;
        let d = ((l & 0x18) ^ 0x40) as u16;
        let scr = d << 8 | e;
        for k in 0..0x60u16 {
            let ch = base.wrapping_add(k * 8);
            let first = self.mem.r(scr) ^ self.mem.r(ch);
            let inv = match first {
                0 => 0u8,
                0xFF => 0xFF,
                _ => continue,
            };
            let ok = (1..8u16).all(|r| self.mem.r(scr + r * 0x100) ^ self.mem.r(ch.wrapping_add(r)) ^ inv == 0);
            if ok {
                return Ok(vec![0x20 + k as u8]);
            }
        }
        Ok(Vec::new())
    }

    /// The colour set-up of CLASS-09 (PLOT/DRAW/CIRCLE) before colour
    /// items: TEMPS, MASK-T |= &F8, no PAPER 9.
    pub fn class_09(&mut self) {
        self.mem.set_bit(TV_FLAG, 0, false);
        self.temps();
        let m = self.mem.r(MASK_T) | 0xF8;
        self.mem.w(MASK_T, m);
        self.mem.set_bit(P_FLAG, 6, false);
    }

    /// DRAW-LINE: from COORDS by the two increments on the calculator
    /// stack (x below y).
    fn draw_line_calc(&mut self, c: &mut Calc) -> R<()> {
        let y = c.pop();
        let x = c.pop();
        self.draw_line(x, y)
    }

    pub fn draw_line(&mut self, x: Fp, y: Fp) -> R<()> {
        let (b0, d) = stk_to_a_fp(y)?;
        let (c0, e) = stk_to_a_fp(x)?;
        let dy: u8 = if d { 0xFF } else { 1 };
        let dx: u8 = if e { 0xFF } else { 1 };
        // (smaller, larger) and the straight step
        let (l, h, step) = if c0 < b0 {
            (c0, b0, (dy, 0u8)) // vertical step (dy, 0)
        } else {
            if c0 == 0 && b0 == 0 {
                return Ok(());
            }
            (b0, c0, (0u8, dx)) // horizontal step (0, dx)
        };
        let diag = (dy, dx);
        let mut a: u8 = h >> 1;
        for _ in 0..h {
            let (s, carry) = a.overflowing_add(l);
            let (sy, sx) = if carry || s >= h {
                a = s.wrapping_sub(h);
                diag
            } else {
                a = s;
                step
            };
            let cx = self.mem.r(COORDS);
            let cy = self.mem.r(COORDS + 1);
            let ny = sy.wrapping_add(cy);
            let t = sx.wrapping_add(1);
            let (sum, carry) = t.overflowing_add(cx);
            if carry {
                if sum != 0 {
                    return Err(E_INT_RANGE);
                }
            } else if sum == 0 {
                return Err(E_INT_RANGE);
            }
            let nx = sum.wrapping_sub(1);
            self.plot_sub(nx, ny)?;
        }
        Ok(())
    }

    /// DRAW x,y.
    pub fn draw(&mut self, x: f64, y: f64) -> R<()> {
        self.draw_line(fp(x)?, fp(y)?)?;
        self.temps();
        Ok(())
    }

    /// DRAW x,y,g: the ROM's arc.
    pub fn draw_arc(&mut self, x: f64, y: f64, g: f64) -> R<()> {
        let mut c = Calc::new();
        c.push(fp(x)?);
        c.push(fp(y)?);
        c.push(fp(g)?);
        let r = (|| -> R<()> {
            let pc = c.exec(0x2395).map_err(fe)?;
            if pc == 0x23A0 {
                return self.line_draw(&mut c);
            }
            // continues at DR-SIN-NZ up to the end-calc at 23B4
            if c.stack.last().unwrap()[0] < 0x81 {
                c.exec(0x23BB).map_err(fe)?;
                return self.line_draw(&mut c);
            }
            let b = cd_prms1(&mut c)?;
            c.exec_until(0x23C6, 0x23FB).map_err(fe)?;
            let e = c.pop()[0];
            if e < 0x81 {
                return self.line_draw(&mut c);
            }
            c.exec(0x2406).map_err(fe)?;
            c.push(romfp::small_int(self.mem.r(COORDS) as i32));
            c.exec(0x240F).map_err(fe)?;
            c.push(romfp::small_int(self.mem.r(COORDS + 1) as i32));
            c.exec(0x241A).map_err(fe)?;
            self.drw_steps(&mut c, b)
        })();
        r?;
        Ok(())
    }

    /// LINE-DRAW (2477): the final line, then TEMPS.
    fn line_draw(&mut self, c: &mut Calc) -> R<()> {
        self.draw_line_calc(c)?;
        self.temps();
        Ok(())
    }

    /// DRW-STEPS / ARC-LOOP (2420): `b` arcs.
    fn drw_steps(&mut self, c: &mut Calc, b: u8) -> R<()> {
        let mut b = b.wrapping_sub(1);
        if b != 0 {
            let mut first = true;
            loop {
                if !first {
                    c.exec(0x2426).map_err(fe)?;
                }
                first = false;
                // ARC-START
                c.exec(0x243B).map_err(fe)?;
                c.push(romfp::small_int(self.mem.r(COORDS) as i32));
                c.exec(0x2448).map_err(fe)?;
                c.push(romfp::small_int(self.mem.r(COORDS + 1) as i32));
                c.exec(0x2457).map_err(fe)?;
                self.draw_line_calc(c)?;
                b = b.wrapping_sub(1);
                if b == 0 {
                    break;
                }
            }
        }
        // ARC-END
        c.exec(0x2460).map_err(fe)?;
        c.push(romfp::small_int(self.mem.r(COORDS) as i32));
        c.exec(0x246B).map_err(fe)?;
        c.push(romfp::small_int(self.mem.r(COORDS + 1) as i32));
        c.exec(0x2475).map_err(fe)?;
        self.line_draw(c)
    }

    /// CIRCLE x,y,z.
    pub fn circle(&mut self, x: f64, y: f64, z: f64) -> R<()> {
        let mut c = Calc::new();
        c.push(fp(x)?);
        c.push(fp(y)?);
        c.push(fp(z)?);
        c.exec(0x232E).map_err(fe)?;
        if c.stack.last().unwrap()[0] < 0x81 {
            c.pop();
            return self.plot_calc(&mut c);
        }
        c.exec(0x233C).map_err(fe)?;
        c.stack.last_mut().unwrap()[0] = 0x83;
        c.exec(0x2341).map_err(fe)?;
        let b = cd_prms1(&mut c)?;
        c.exec(0x2349).map_err(fe)?;
        if c.stack.last().unwrap()[0] < 0x80 {
            c.exec(0x2353).map_err(fe)?;
            return self.plot_calc(&mut c);
        }
        c.exec(0x235B).map_err(fe)?;
        c.mem[10] = c.mem[10].wrapping_add(1); // mem-2 exponent
        let l = find_int1(romfp::to_f64(c.pop()))?;
        let h = find_int1(romfp::to_f64(c.pop()))?;
        self.mem.w(COORDS, l);
        self.mem.w(COORDS + 1, h);
        self.drw_steps(&mut c, b)
    }

    /// PLOT with x, y on the calculator stack.
    fn plot_calc(&mut self, c: &mut Calc) -> R<()> {
        let y = c.pop();
        let x = c.pop();
        let (yy, _) = stk_to_a_fp(y)?;
        let (xx, _) = stk_to_a_fp(x)?;
        self.plot_sub(xx, yy)?;
        self.temps();
        Ok(())
    }
}

/// CD-PRMS1: the arc count.
fn cd_prms1(c: &mut Calc) -> R<u8> {
    c.exec(0x247E).map_err(fe)?;
    let a1 = c.pop();
    let a = match romfp::fp_to_a(a1).map_err(fe)?.0 {
        None => 0xFC,
        Some(v) => {
            let (s, carry) = (v & 0xFC).overflowing_add(4);
            if carry { 0xFC } else { s }
        }
    };
    c.push(romfp::small_int(a as i32));
    c.exec(0x249C).map_err(fe)?;
    Ok(a)
}

fn fe(e: romfp::FpError) -> u8 {
    match e {
        romfp::FpError::Overflow => crate::rt::E_NUMBER_TOO_BIG,
        romfp::FpError::Invalid => crate::rt::E_INVALID_ARG,
        romfp::FpError::Range => E_INT_RANGE,
    }
}

fn fp(x: f64) -> R<Fp> {
    romfp::from_f64(x).map_err(fe)
}

fn stk_to_a_fp(f: Fp) -> R<(u8, bool)> {
    match romfp::fp_to_a(f).map_err(fe)? {
        (Some(a), neg) => Ok((a, neg)),
        _ => Err(E_INT_RANGE),
    }
}
