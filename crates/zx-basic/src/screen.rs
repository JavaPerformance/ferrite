//! The ROM's screen output, ported routine by routine (PRINT-OUT, PO-ANY,
//! PR-ALL, PO-ATTR, PO-SCR, CL-SET, CL-SCROLL, CL-LINE, CLS, TEMPS, the
//! colour items) onto a 64K memory image holding the system variables.

use crate::romfp::ROM;

// System variables.
pub const TVDATA: u16 = 0x5C0E;
pub const CHARS: u16 = 0x5C36;
pub const ERR_NR: u16 = 0x5C3A;
pub const FLAGS: u16 = 0x5C3B;
pub const TV_FLAG: u16 = 0x5C3C;
pub const BORDCR: u16 = 0x5C48;
pub const CHANS: u16 = 0x5C4F;
pub const CURCHL: u16 = 0x5C51;
pub const FLAGS2: u16 = 0x5C6A;
pub const DF_SZ: u16 = 0x5C6B;
pub const UDG: u16 = 0x5C7B;
pub const COORDS: u16 = 0x5C7D;
pub const P_POSN: u16 = 0x5C7F;
pub const ECHO_E: u16 = 0x5C82;
pub const DF_CC: u16 = 0x5C84;
pub const DF_CCL: u16 = 0x5C86;
pub const S_POSN: u16 = 0x5C88;
pub const S_POSNL: u16 = 0x5C8A;
pub const SCR_CT: u16 = 0x5C8C;
pub const ATTR_P: u16 = 0x5C8D;
pub const MASK_P: u16 = 0x5C8E;
pub const ATTR_T: u16 = 0x5C8F;
pub const MASK_T: u16 = 0x5C90;
pub const P_FLAG: u16 = 0x5C91;

/// Error report (ERR_NR value: report code - 1).
pub type Err = u8;
pub const E_OUT_OF_SCREEN: Err = 0x04;
pub const E_INT_RANGE: Err = 0x0A;
pub const E_COLOUR: Err = 0x13;
pub const E_STREAM: Err = 0x17;

/// Which channel output is going to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chan {
    K,
    S,
    /// The printer: output is discarded.
    P,
}

/// Output state of a channel's routine (PRINT-OUT or waiting for the
/// operands of a control code, as the ROM changes the output address).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OutState {
    #[default]
    Normal,
    /// PO-TV-2: waiting for the first of two operands (AT/TAB).
    TwoFirst,
    /// PO-CONT: waiting for the last operand.
    Last,
}

/// Memory with dirty-page tracking (the Spectrum's 64K map).
pub struct Mem {
    pub m: Box<[u8; 65536]>,
    /// Pages (256 bytes) written since the last flush.
    pub dirty: [bool; 256],
}

impl Mem {
    pub fn new() -> Mem {
        let mut m: Box<[u8; 65536]> = vec![0u8; 65536].into_boxed_slice().try_into().unwrap();
        m[..16384].copy_from_slice(ROM);
        Mem { m, dirty: [false; 256] }
    }

    #[inline]
    pub fn r(&self, a: u16) -> u8 {
        self.m[a as usize]
    }

    #[inline]
    pub fn w(&mut self, a: u16, v: u8) {
        if a >= 0x4000 {
            self.m[a as usize] = v;
            self.dirty[(a >> 8) as usize] = true;
        }
    }

    #[inline]
    pub fn r16(&self, a: u16) -> u16 {
        self.r(a) as u16 | (self.r(a.wrapping_add(1)) as u16) << 8
    }

    #[inline]
    pub fn w16(&mut self, a: u16, v: u16) {
        self.w(a, v as u8);
        self.w(a.wrapping_add(1), (v >> 8) as u8);
    }

    #[inline]
    pub fn bit(&self, a: u16, b: u8) -> bool {
        self.r(a) & (1 << b) != 0
    }

    #[inline]
    pub fn set_bit(&mut self, a: u16, b: u8, on: bool) {
        let v = self.r(a);
        self.w(a, if on { v | (1 << b) } else { v & !(1 << b) });
    }
}

impl Default for Mem {
    fn default() -> Self {
        Mem::new()
    }
}

/// Screen output state on top of the memory.
pub struct Screen {
    pub mem: Mem,
    pub chan: Chan,
    pub out_k: OutState,
    pub out_s: OutState,
    /// Set when output has scrolled the display (for statistics).
    pub scrolls: u64,
}

pub type R<T> = Result<T, Err>;

impl Screen {
    pub fn new(mem: Mem) -> Screen {
        Screen { mem, chan: Chan::S, out_k: OutState::Normal, out_s: OutState::Normal, scrolls: 0 }
    }

    fn lower(&self) -> bool {
        self.mem.bit(TV_FLAG, 0)
    }

    fn printer(&self) -> bool {
        self.mem.bit(FLAGS, 1)
    }

    // ------------------------------------------------ channels

    /// CHAN-OPEN for streams -3..15 (0xFD..0x0F).
    pub fn chan_open(&mut self, stream: u8) -> R<()> {
        let a = (stream as u16).wrapping_mul(2).wrapping_add(0x16) & 0xFF;
        let sa = 0x5C00 | a;
        let data = self.mem.r16(sa);
        if data == 0 {
            return Err(E_STREAM);
        }
        let base = self.mem.r16(CHANS).wrapping_add(data).wrapping_sub(1);
        self.mem.w16(CURCHL, base);
        // CHAN-FLAG
        self.mem.set_bit(FLAGS2, 4, false);
        let code = self.mem.r(base.wrapping_add(4));
        match code {
            b'K' => {
                self.mem.set_bit(TV_FLAG, 0, true);
                self.mem.set_bit(FLAGS, 5, false);
                self.mem.set_bit(FLAGS2, 4, true);
                self.mem.set_bit(FLAGS, 1, false);
                self.temps();
                self.chan = Chan::K;
            }
            b'S' => {
                self.mem.set_bit(TV_FLAG, 0, false);
                self.mem.set_bit(FLAGS, 1, false);
                self.temps();
                self.chan = Chan::S;
            }
            b'P' => {
                self.mem.set_bit(FLAGS, 1, true);
                self.chan = Chan::P;
            }
            _ => self.chan = Chan::P,
        }
        Ok(())
    }

    /// RST 10 through the current channel.
    pub fn out(&mut self, ch: u8) -> R<()> {
        match self.chan {
            Chan::P => Ok(()),
            Chan::K | Chan::S => self.print_out(ch),
        }
    }

    pub fn out_str(&mut self, s: &[u8]) -> R<()> {
        for &c in s {
            self.out(c)?;
        }
        Ok(())
    }

    fn state(&mut self) -> &mut OutState {
        match self.chan {
            Chan::K => &mut self.out_k,
            _ => &mut self.out_s,
        }
    }

    // ------------------------------------------------ PRINT-OUT

    /// PRINT-OUT (and the operand routines PO-TV-2 / PO-CONT).
    pub fn print_out(&mut self, a: u8) -> R<()> {
        match *self.state() {
            OutState::TwoFirst => {
                // PO-TV-2: save the first operand, wait for the second
                self.mem.w(TVDATA + 1, a);
                *self.state() = OutState::Last;
                return Ok(());
            }
            OutState::Last => {
                *self.state() = OutState::Normal;
                return self.po_cont(a);
            }
            OutState::Normal => {}
        }
        let (b, c, hl) = self.po_fetch();
        if a >= b' ' {
            return self.po_able(a, b, c, hl);
        }
        if a < 6 || a >= 0x18 {
            return self.po_able(b'?', b, c, hl);
        }
        match a {
            0x06 => self.po_comma(),
            0x08 => self.po_back(b, c),
            0x09 => self.po_right(b, c, hl),
            0x0D => self.po_enter(b, c),
            0x10..=0x15 => {
                // PO-1-OPER
                self.mem.w(TVDATA, a);
                *self.state() = OutState::Last;
                Ok(())
            }
            0x16 | 0x17 => {
                // PO-2-OPER
                self.mem.w(TVDATA, a);
                *self.state() = OutState::TwoFirst;
                Ok(())
            }
            _ => self.po_able(b'?', b, c, hl),
        }
    }

    /// PO-CONT: the last operand has arrived.
    fn po_cont(&mut self, a: u8) -> R<()> {
        let l = self.mem.r(TVDATA);
        let h = self.mem.r(TVDATA + 1);
        let d = a;
        if l < 0x16 {
            return self.co_temp_5(l, d);
        }
        if l == 0x16 {
            // AT: B = H (line), C = D (column)
            let line = h;
            let col = d;
            let x = 0x1Fu8.checked_sub(col).ok_or(E_INT_RANGE)?;
            let c = x + 2;
            if self.printer() {
                return self.cl_set(line, c);
            }
            let y = 0x16u8.checked_sub(line).ok_or(E_INT_RANGE)?;
            let y = y + 1;
            let b = y + 1;
            if self.lower() {
                let b = self.po_scr(b)?;
                return self.cl_set(b, c);
            }
            if y < self.mem.r(DF_SZ) {
                return Err(E_OUT_OF_SCREEN);
            }
            return self.cl_set(b, c);
        }
        // TAB: first operand
        self.po_fill(h)
    }

    /// PO-FETCH.
    pub fn po_fetch(&self) -> (u8, u8, u16) {
        if self.printer() {
            return (0, self.mem.r(P_POSN), self.mem.r16(0x5C80));
        }
        if !self.lower() {
            let bc = self.mem.r16(S_POSN);
            ((bc >> 8) as u8, bc as u8, self.mem.r16(DF_CC))
        } else {
            let bc = self.mem.r16(S_POSNL);
            ((bc >> 8) as u8, bc as u8, self.mem.r16(DF_CCL))
        }
    }

    /// PO-STORE.
    pub fn po_store(&mut self, b: u8, c: u8, hl: u16) {
        if self.printer() {
            self.mem.w(P_POSN, c);
            self.mem.w16(0x5C80, hl);
            return;
        }
        let bc = (b as u16) << 8 | c as u16;
        if !self.lower() {
            self.mem.w16(S_POSN, bc);
            self.mem.w16(DF_CC, hl);
        } else {
            self.mem.w16(S_POSNL, bc);
            self.mem.w16(ECHO_E, bc);
            self.mem.w16(DF_CCL, hl);
        }
    }

    fn po_back(&mut self, b: u8, c: u8) -> R<()> {
        let mut b = b;
        let mut c = c + 1;
        if c == 0x22 {
            if self.printer() {
                c = 0x21;
            } else {
                b += 1;
                c = 2;
                if b == 0x18 {
                    b -= 1;
                    c = 0x21;
                }
            }
        }
        self.cl_set(b, c)
    }

    fn po_right(&mut self, b: u8, c: u8, hl: u16) -> R<()> {
        let pf = self.mem.r(P_FLAG);
        self.mem.w(P_FLAG, 1);
        let r = self.po_char(b' ', b, c, hl);
        self.mem.w(P_FLAG, pf);
        // The ROM returns without PO-STORE (a known bug): position unchanged.
        r.map(|_| ())
    }

    fn po_enter(&mut self, b: u8, _c: u8) -> R<()> {
        if self.printer() {
            return Ok(());
        }
        let c = 0x21;
        let b = self.po_scr(b)?;
        self.cl_set(b - 1, c)
    }

    fn po_comma(&mut self) -> R<()> {
        let (_, c, _) = self.po_fetch();
        let a = c.wrapping_sub(2) & 0x10;
        self.po_fill(a)
    }

    /// PO-FILL: print spaces to reach column `a` (mod 32).
    fn po_fill(&mut self, a: u8) -> R<()> {
        let (_, c, _) = self.po_fetch();
        let n = a.wrapping_add(c).wrapping_sub(1) & 0x1F;
        if n == 0 {
            return Ok(());
        }
        self.mem.set_bit(FLAGS, 0, true);
        for _ in 0..n {
            self.po_save(b' ')?;
        }
        Ok(())
    }

    /// PO-SAVE: print a character recursively (via the current channel).
    fn po_save(&mut self, a: u8) -> R<()> {
        self.out(a)
    }

    /// PO-ABLE: print a printable code and store the position.
    fn po_able(&mut self, a: u8, b: u8, c: u8, hl: u16) -> R<()> {
        let (b, c, hl) = self.po_any(a, b, c, hl)?;
        self.po_store(b, c, hl);
        Ok(())
    }

    /// PO-ANY.
    fn po_any(&mut self, a: u8, b: u8, c: u8, hl: u16) -> R<(u8, u8, u16)> {
        if a < 0x80 {
            return self.po_char(a, b, c, hl);
        }
        if a < 0x90 {
            // block graphics built in MEMBOT
            let g = block_graphic(a);
            return self.pr_all(g, b, c, hl);
        }
        if a < 0xA5 {
            let base = self.mem.r16(UDG);
            let g = self.glyph(base.wrapping_add(((a - 0x90) as u16) * 8));
            return self.pr_all(g, b, c, hl);
        }
        self.po_tokens(a - 0xA5)?;
        Ok(self.po_fetch())
    }

    fn glyph(&self, addr: u16) -> [u8; 8] {
        let mut g = [0u8; 8];
        for (i, v) in g.iter_mut().enumerate() {
            *v = self.mem.r(addr.wrapping_add(i as u16));
        }
        g
    }

    /// PO-CHAR.
    fn po_char(&mut self, a: u8, b: u8, c: u8, hl: u16) -> R<(u8, u8, u16)> {
        self.mem.set_bit(FLAGS, 0, a == b' ');
        let base = self.mem.r16(CHARS);
        let g = self.glyph(base.wrapping_add(a as u16 * 8));
        self.pr_all(g, b, c, hl)
    }

    /// PR-ALL: print an 8x8 form at the position, scrolling if needed.
    fn pr_all(&mut self, g: [u8; 8], b: u8, c: u8, hl: u16) -> R<(u8, u8, u16)> {
        let mut b = b;
        let mut c = c;
        let mut hl = hl;
        let a = 0x21u8;
        if c.wrapping_sub(1) == 0 {
            b = b.wrapping_sub(1);
            c = a;
            if self.printer() {
                // printer buffer emptied: nothing to do (output discarded)
            }
        }
        if a == c {
            // a new line: scroll if necessary (PO-SCR returns via CL-SET)
            let nb = self.po_scr(b)?;
            b = nb;
            self.cl_set_noerr(b, c);
            let (_, _, h) = self.po_fetch();
            hl = h;
        }
        let pflag = self.mem.r(P_FLAG);
        let over: u8 = if pflag & 1 != 0 { 0xFF } else { 0 };
        let inverse: u8 = if pflag & 4 != 0 { 0xFF } else { 0 };
        if self.printer() {
            return Ok((b, c.wrapping_sub(1), hl.wrapping_add(1)));
        }
        let mut de = hl;
        for &row in g.iter() {
            let old = self.mem.r(de);
            let v = (old & over) ^ row ^ inverse;
            self.mem.w(de, v);
            de = de.wrapping_add(0x100);
        }
        // PO-ATTR with H one less than the last row's high byte
        self.po_attr(de.wrapping_sub(0x100));
        Ok((b, c.wrapping_sub(1), hl.wrapping_add(1)))
    }

    /// PO-ATTR: set the attribute for display address `hl`.
    pub fn po_attr(&mut self, hl: u16) {
        let h = ((hl >> 8) as u8).rotate_right(3) & 0x03 | 0x58;
        let addr = (h as u16) << 8 | (hl & 0xFF);
        let e = self.mem.r(ATTR_T);
        let d = self.mem.r(MASK_T);
        let mut a = ((self.mem.r(addr) ^ e) & d) ^ e;
        let pf = self.mem.r(P_FLAG);
        if pf & 0x40 != 0 {
            a &= 0xC7;
            if a & 4 == 0 {
                a ^= 0x38;
            }
        }
        if pf & 0x10 != 0 {
            a &= 0xF8;
            if a & 0x20 == 0 {
                a ^= 0x07;
            }
        }
        self.mem.w(addr, a);
    }

    // ------------------------------------------------ tokens/messages

    /// PO-TOKENS: print token `n` (0 = RND) with the ROM's spacing.
    pub fn po_tokens(&mut self, n: u8) -> R<()> {
        self.po_table(0x0095, n, n)
    }

    /// PO-MSG: message `n` of the table at `table` (no trailing space).
    pub fn po_msg(&mut self, table: u16, n: u8) -> R<()> {
        self.po_table(table, n, 0)
    }

    fn po_table(&mut self, table: u16, n: u8, d: u8) -> R<()> {
        let mut de = po_search(table, n);
        let leading = if n < 0x20 { false } else { ROM[de as usize] >= b'A' };
        if leading && !self.mem.bit(FLAGS, 0) {
            self.po_save(b' ')?;
        }
        let mut last;
        loop {
            let code = ROM[de as usize];
            self.po_save(code & 0x7F)?;
            de += 1;
            last = code.wrapping_add(code);
            if code & 0x80 != 0 {
                break;
            }
        }
        // trailing space
        if last != 0x48 && last < 0x82 {
            return Ok(());
        }
        if d < 3 {
            return Ok(());
        }
        self.po_save(b' ')
    }

    // ------------------------------------------------ scrolling

    /// PO-SCR: test for scroll on line `b`; returns the line to use (the
    /// ROM returns via CL-SET).
    fn po_scr(&mut self, b: u8) -> R<u8> {
        if self.printer() {
            return Ok(b);
        }
        if self.lower() {
            return self.po_scr_4(b);
        }
        let df_sz = self.mem.r(DF_SZ);
        if b < df_sz {
            return Err(E_OUT_OF_SCREEN);
        }
        if b != df_sz {
            return Ok(b);
        }
        // (automatic listings do not happen natively)
        // PO-SCR-2: 'scroll?' is never asked; the counter is reset as if
        // a key had been pressed.
        let ct = self.mem.r(SCR_CT).wrapping_sub(1);
        self.mem.w(SCR_CT, ct);
        if ct == 0 {
            self.mem.w(SCR_CT, 0x18u8.wrapping_sub(b));
        }
        // PO-SCR-3
        self.cl_sc_all();
        let lb = self.mem.r(DF_SZ) + 1;
        let hl = cl_addr(lb);
        let h = ((hl >> 8) as u8).rotate_right(3) & 0x03 | 0x58;
        let lower_attr = (h as u16) << 8 | (hl & 0xFF);
        let a = self.mem.r(0x5AE0);
        let cval = self.mem.r(lower_attr);
        for i in 0..32u16 {
            self.mem.w(lower_attr + i, a);
            self.mem.w(0x5AE0 + i, cval);
        }
        Ok(lb)
    }

    /// PO-SCR-4: the lower part of the display.
    fn po_scr_4(&mut self, b: u8) -> R<u8> {
        if b < 2 {
            return Err(E_OUT_OF_SCREEN);
        }
        let s = b as i32 + self.mem.r(DF_SZ) as i32 - 0x19;
        if s >= 0 {
            return Ok(b);
        }
        let n = (-s) as u8;
        let attr_t = self.mem.r16(ATTR_T);
        let pflag = self.mem.r(P_FLAG);
        let tvd = self.mem.r(P_FLAG + 1);
        self.temps();
        for _ in 0..n {
            let old = self.mem.r(DF_SZ);
            let new = old + 1;
            self.mem.w(DF_SZ, new);
            let mut lines = old;
            let sp_hi = self.mem.r(S_POSN + 1);
            if new >= sp_hi {
                self.mem.w(S_POSN + 1, sp_hi + 1);
                lines = 0x18;
            }
            self.cl_scroll(lines);
        }
        self.mem.w(P_FLAG, pflag);
        self.mem.w(P_FLAG + 1, tvd);
        self.mem.w16(ATTR_T, attr_t);
        let bc = self.mem.r16(S_POSN);
        self.mem.set_bit(TV_FLAG, 0, false);
        self.cl_set_noerr((bc >> 8) as u8, bc as u8);
        self.mem.set_bit(TV_FLAG, 0, true);
        Ok(b)
    }

    /// CL-SC-ALL: scroll the whole upper display (23 lines).
    fn cl_sc_all(&mut self) {
        self.cl_scroll(0x17);
    }

    /// CL-SCROLL: scroll the bottom `b` lines up by one.
    pub fn cl_scroll(&mut self, b: u8) {
        self.scrolls += 1;
        // Lines 24-b .. 23 move up one; B=24 behaves like 23 (the ROM's
        // extra moves go into the ROM area and are lost).
        let top = 23usize.saturating_sub(b as usize); // first line scrolled into
        let m = &mut self.mem;
        // pixel rows: move character lines top+1 .. 23 up to top .. 22
        for line in top..23 {
            for px in 0..8 {
                let dst = line_addr(line, px);
                let src = line_addr(line + 1, px);
                for x in 0..32 {
                    let v = m.m[(src + x) as usize];
                    m.m[(dst + x) as usize] = v;
                }
            }
        }
        for line in top..23 {
            let dst = 0x5800 + line * 32;
            for x in 0..32 {
                let v = m.m[dst + 32 + x];
                m.m[dst + x] = v;
            }
        }
        for p in 0x40..0x5B {
            m.dirty[p] = true;
        }
        self.cl_line(1);
    }

    /// CL-LINE: clear the bottom `b` lines.
    pub fn cl_line(&mut self, b: u8) {
        let top = 24usize.saturating_sub(b as usize);
        let attr = if self.lower() { self.mem.r(BORDCR) } else { self.mem.r(ATTR_P) };
        let m = &mut self.mem;
        for line in top..24 {
            for px in 0..8 {
                let a = line_addr(line, px);
                for x in 0..32 {
                    m.m[(a + x) as usize] = 0;
                }
            }
            for x in 0..32 {
                m.m[0x5800 + line * 32 + x] = attr;
            }
        }
        for p in 0x40..0x5B {
            m.dirty[p] = true;
        }
    }

    /// CL-SET: set the print position for line `b` (counted from the
    /// bottom, 24-n), column `c` (33-n).
    pub fn cl_set(&mut self, b: u8, c: u8) -> R<()> {
        self.cl_set_noerr(b, c);
        Ok(())
    }

    fn cl_set_noerr(&mut self, b: u8, c: u8) {
        let mut hl: u16 = 0x5B00;
        if !self.printer() {
            let mut a = b;
            if self.lower() {
                a = a.wrapping_add(self.mem.r(DF_SZ)).wrapping_sub(0x18);
            }
            hl = cl_addr(a);
        }
        let e = 0x21u8.wrapping_sub(c);
        hl = hl.wrapping_add(e as u16);
        self.po_store(b, c, hl);
    }

    // ------------------------------------------------ colours

    /// TEMPS: permanent colours to the temporary ones.
    pub fn temps(&mut self) {
        let (attr, mask) = if self.lower() {
            (self.mem.r(BORDCR), 0)
        } else {
            (self.mem.r(ATTR_P), self.mem.r(MASK_P))
        };
        self.mem.w(ATTR_T, attr);
        self.mem.w(MASK_T, mask);
        let p = self.mem.r(P_FLAG);
        let a = if self.lower() { 0 } else { p.rotate_right(1) };
        self.mem.w(P_FLAG, ((a ^ p) & 0x55) ^ p);
    }

    /// CO-TEMP-5: control code 0x10..0x15 with parameter `d`.
    pub fn co_temp_5(&mut self, code: u8, d: u8) -> R<()> {
        match code {
            0x10 | 0x11 => {
                // INK / PAPER
                let ink = code == 0x10;
                let (mut a, b) = if ink { (d, 0x07u8) } else { (d.wrapping_shl(3), 0x38u8) };
                if d >= 10 {
                    return Err(E_COLOUR);
                }
                if d >= 8 {
                    a = self.mem.r(ATTR_T);
                    if d == 9 {
                        a = !(a | b) & 0x24;
                        if a != 0 {
                            a = b;
                        }
                    }
                }
                self.co_change(ATTR_T, a, b);
                let m = if d > 7 { 0xFF } else { 0 };
                self.co_change(MASK_T, m, b);
                let b2 = b.rotate_left(2) & 0x50;
                let m = if d > 8 { 0xFF } else { 0 };
                self.co_change(P_FLAG, m, b2);
                Ok(())
            }
            0x12 | 0x13 => {
                // FLASH / BRIGHT
                let flash = code == 0x12;
                let (a, b) = if flash { (d.rotate_right(1), 0x80u8) } else { (d.rotate_right(2), 0x40u8) };
                if d != 8 && d >= 2 {
                    return Err(E_COLOUR);
                }
                self.co_change(ATTR_T, a, b);
                self.co_change(MASK_T, a.rotate_right(3), b);
                Ok(())
            }
            _ => {
                // INVERSE / OVER
                let over = code == 0x15;
                let (a, b) = if over { (d, 0x01u8) } else { (d.rotate_left(2), 0x04u8) };
                if d >= 2 {
                    return Err(E_COLOUR);
                }
                self.co_change(P_FLAG, a, b);
                Ok(())
            }
        }
    }

    fn co_change(&mut self, addr: u16, a: u8, mask: u8) {
        let v = self.mem.r(addr);
        self.mem.w(addr, ((a ^ v) & mask) ^ v);
    }

    /// Make the temporary colours permanent (CLASS-07 tail).
    pub fn temps_to_perm(&mut self) {
        let t = self.mem.r16(ATTR_T);
        self.mem.w16(ATTR_P, t);
        let p = self.mem.r(P_FLAG);
        let a = p.rotate_left(1);
        self.mem.w(P_FLAG, ((a ^ p) & 0xAA) ^ p);
    }

    // ------------------------------------------------ CLS

    /// CLS.
    pub fn cls(&mut self) {
        self.cl_all();
        self.cls_lower();
    }

    /// CLS-LOWER.
    pub fn cls_lower(&mut self) {
        self.mem.set_bit(TV_FLAG, 5, false);
        self.mem.set_bit(TV_FLAG, 0, true);
        self.temps();
        let b = self.mem.r(DF_SZ);
        self.cl_line(b);
        let attr_p = self.mem.r(ATTR_P);
        // lines above 22 that were in the lower part get ATTR-P
        let mut hl: u16 = 0x5AC0;
        // DEC B then DJNZ: DF-SZ - 2 lines (mod 256, as the ROM counts)
        let n = b.wrapping_sub(2) as usize;
        for _ in 0..n {
            for _ in 0..32 {
                hl = hl.wrapping_sub(1);
                self.mem.w(hl, attr_p);
            }
        }
        self.mem.w(DF_SZ, 2);
        self.cl_chan();
    }

    /// CL-CHAN: open K, reset the K channel routines, position 23.
    fn cl_chan(&mut self) {
        let _ = self.chan_open(0xFD);
        self.out_k = OutState::Normal;
        let base = self.mem.r16(CURCHL);
        self.mem.w16(base, 0x09F4);
        self.mem.w16(base.wrapping_add(2), 0x10A8);
        self.cl_set_noerr(0x17, 0x21);
    }

    /// CL-ALL.
    pub fn cl_all(&mut self) {
        self.mem.w16(COORDS, 0);
        self.mem.set_bit(FLAGS2, 0, false);
        self.cl_chan();
        let _ = self.chan_open(0xFE);
        self.temps();
        self.cl_line(0x18);
        self.out_s = OutState::Normal;
        let base = self.mem.r16(CURCHL);
        self.mem.w16(base, 0x09F4);
        self.mem.w(SCR_CT, 1);
        self.cl_set_noerr(0x18, 0x21);
    }
}

/// Address of pixel row `px` of character line `line` (0..23), column 0.
pub fn line_addr(line: usize, px: usize) -> u16 {
    let y = line * 8 + px;
    (0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2)) as u16
}

/// CL-ADDR: display address of the start of line `b` (counted 24-n).
pub fn cl_addr(b: u8) -> u16 {
    let d = 0x18u8.wrapping_sub(b);
    let l = d.rotate_right(3) & 0xE0;
    let h = (d & 0x18) | 0x40;
    (h as u16) << 8 | l as u16
}

/// The 8x8 form of block graphic `code` (0x80..0x8F), as PO-GR-1 builds it.
pub fn block_graphic(code: u8) -> [u8; 8] {
    let mut g = [0u8; 8];
    let half = |b0: bool, b1: bool| -> u8 { (if b0 { 0x0F } else { 0 }) | (if b1 { 0xF0 } else { 0 }) };
    let top = half(code & 1 != 0, code & 2 != 0);
    let bot = half(code & 4 != 0, code & 8 != 0);
    for (i, v) in g.iter_mut().enumerate() {
        *v = if i < 4 { top } else { bot };
    }
    g
}

/// PO-SEARCH: address of entry `n` in the ROM table at `table` (entries
/// terminated by an inverted character; the first entry is skipped like
/// the ROM does with its initial marker).
pub fn po_search(table: u16, n: u8) -> u16 {
    let mut hl = table as usize;
    let mut a = n as u32 + 1;
    loop {
        let inv = ROM[hl] & 0x80 != 0;
        hl += 1;
        if inv {
            a -= 1;
            if a == 0 {
                break;
            }
        }
    }
    hl as u16
}

/// The text of report message `n` (ERR_NR+1: 0 = "OK").
pub fn report_message(n: u8) -> String {
    let mut de = po_search(0x1391, n) as usize;
    let mut s = String::new();
    loop {
        let c = ROM[de];
        s.push((c & 0x7F) as char);
        de += 1;
        if c & 0x80 != 0 {
            break;
        }
    }
    s
}
