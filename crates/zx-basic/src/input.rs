//! INPUT: the lower-screen line editor driven by the ROM's keyboard
//! routine (LAST-K and the new-key flag), one key per frame, with the
//! ROM's modes (L/C/E/G, CAPS LOCK), DELETE, cursor keys, STOP and ENTER.

use crate::eval::{Ev, Val};
use crate::rt::*;
use crate::screen::*;

pub type R<T> = Result<T, u8>;

/// Where an INPUT value goes (subscripts already evaluated, as the ROM
/// finds the destination before editing).
#[derive(Clone, Debug)]
pub enum Target {
    Num(usize),
    Arr(u8, usize),
    Str(u8, Vec<Vec<SubVal>>),
}

#[derive(Clone, Debug)]
pub struct InputState {
    /// 0 number, 1 string, 2 LINE.
    pub kind: u32,
    pub buf: Vec<u8>,
    pub cur: usize,
    /// Lower-screen position where the input line starts (S-POSNL).
    start_b: u8,
    start_c: u8,
    /// Scroll count when the start was recorded.
    scrolls: u64,
    /// Where a rejected entry went wrong (the ROM's X-PTR '?' marker).
    err_pos: Option<usize>,
}

impl Rt {
    pub fn input_begin(&mut self) -> R<()> {
        self.scr.chan_open(1)?;
        self.scr.cls_lower();
        self.mem().w(TV_FLAG, 1);
        Ok(())
    }

    pub fn input_start(&mut self, kind: u32) -> R<()> {
        let s = &mut self.scr;
        if s.chan != Chan::K {
            // INPUT from another stream: treat as the keyboard
            s.chan_open(1)?;
        }
        s.mem.set_bit(FLAGS, 3, true);
        s.mem.w(crate::rt::MODE, 0);
        s.mem.set_bit(FLAGS, 5, false);
        let (b, c, _) = s.po_fetch();
        let (buf, cur) = if kind == 1 { (b"\"\"".to_vec(), 1) } else { (Vec::new(), 0) };
        self.input = Some(InputState { kind, buf, cur, start_b: b, start_c: c, scrolls: s.scrolls, err_pos: None });
        self.input_show(true);
        Ok(())
    }

    /// Reprint the input line from its start, with the cursor if `cursor`.
    fn input_show(&mut self, cursor: bool) {
        let Some(st) = self.input.clone() else { return };
        let s = &mut self.scr;
        // the line may have moved up if the lower screen scrolled
        let moved = (s.scrolls - st.scrolls) as u8;
        let b = st.start_b.wrapping_add(moved);
        s.mem.set_bit(TV_FLAG, 0, true);
        let _ = s.cl_set(b, st.start_c);
        s.out_k = OutState::Normal;
        let caps = s.mem.bit(FLAGS2, 3);
        let mode = s.mem.r(crate::rt::MODE);
        let curs = match mode {
            1 => b'E',
            2 => b'G',
            _ => {
                if caps {
                    b'C'
                } else {
                    b'L'
                }
            }
        };
        let mut printed = 0usize;
        for (i, &ch) in st.buf.iter().enumerate() {
            if cursor && st.err_pos == Some(i) {
                out_flash(s, b'?');
                printed += 1;
            }
            if cursor && i == st.cur {
                out_flash(s, curs);
                printed += 1;
            }
            let _ = s.out(ch);
            printed += 1;
        }
        if cursor && st.err_pos.is_some_and(|p| p >= st.buf.len()) {
            out_flash(s, b'?');
            printed += 1;
        }
        if cursor && st.cur >= st.buf.len() {
            out_flash(s, curs);
            printed += 1;
        }
        // blank what a longer previous version left behind
        let (_, c, _) = s.po_fetch();
        let save = s.po_fetch();
        let left = c.saturating_sub(1) as usize;
        for _ in 0..left.min(32) {
            let _ = s.out(b' ');
        }
        s.po_store(save.0, save.1, save.2);
        let _ = printed;
        if let Some(inp) = &mut self.input {
            inp.start_b = b;
            inp.scrolls = s.scrolls;
        }
    }

    /// Process a new key, if any. 1 = still editing, 0 = value assigned.
    pub fn input_poll(&mut self, vars: *mut f64) -> R<u32> {
        if !self.m().bit(FLAGS, 5) {
            return Ok(1);
        }
        let key = self.m().r(LAST_K);
        self.mem().set_bit(FLAGS, 5, false);
        self.key_click();
        let Some(mut st) = self.input.take() else { return Ok(0) };
        st.err_pos = None;
        let mut done = false;
        match key {
            0x20.. => {
                st.buf.insert(st.cur, key);
                st.cur += 1;
                // ADD-CHAR leaves G mode but cancels E mode
                let m = self.m().r(crate::rt::MODE) & !1;
                self.mem().w(crate::rt::MODE, m);
            }
            0x10..=0x1F => {
                // a colour control from E mode digits, with its parameter
                let (code, par) = if key >= 0x18 { (0x10, key & 7) } else { (0x11, key & 7) };
                st.buf.insert(st.cur, code);
                st.buf.insert(st.cur + 1, par);
                st.cur += 2;
                self.mem().w(crate::rt::MODE, 0);
            }
            0x00..=0x05 => {
                let code = (key >> 1) + 0x12;
                st.buf.insert(st.cur, code);
                st.buf.insert(st.cur + 1, key & 1);
                st.cur += 2;
                self.mem().w(crate::rt::MODE, 0);
            }
            0x06 => {
                let v = self.m().r(FLAGS2) ^ 0x08;
                self.mem().w(FLAGS2, v);
            }
            0x0E | 0x0F => {
                let m = key - 0x0D;
                let old = self.m().r(crate::rt::MODE);
                self.mem().w(crate::rt::MODE, if old == m { 0 } else { m });
            }
            0x08 => {
                if st.cur > 0 {
                    st.cur -= 1;
                }
            }
            0x09 => {
                if st.cur < st.buf.len() {
                    st.cur += 1;
                }
            }
            0x0C => {
                if st.cur > 0 {
                    st.cur -= 1;
                    st.buf.remove(st.cur);
                }
            }
            0x07 => {
                st.buf.clear();
                st.cur = 0;
            }
            0x0A => {
                self.input = Some(st);
                return Err(E_STOP_IN_INPUT);
            }
            0x0D => done = true,
            _ => {}
        }
        self.input = Some(st.clone());
        if !done {
            self.input_show(true);
            return Ok(1);
        }
        // ENTER: syntax check, then the assignment
        let value = if st.kind == 2 {
            Val::S(st.buf.clone())
        } else {
            let first = st.buf.iter().copied().find(|&c| c != b' ');
            if first == Some(0xE2) {
                return Err(E_STOP_IN_INPUT);
            }
            let mut line = st.buf.clone();
            line.push(0x0D);
            let parsed = crate::parse::parse_runtime_expr(&line, &mut self.syms, &self.defs);
            let e = match parsed {
                Ok(e) if e.is_str() == (st.kind == 1) => e,
                other => {
                    // rejected: the ROM keeps editing, with a rasp and a
                    // flashing '?' where the syntax check stopped
                    let pos = match other {
                        Err((_, p)) => p,
                        _ => st.buf.len(),
                    };
                    st.err_pos = Some(pos.min(st.buf.len()));
                    self.input = Some(st);
                    self.rasp();
                    self.input_show(true);
                    return Ok(1);
                }
            };
            Ev::new(self, vars).value(&e)?
        };
        self.input_show(false);
        let (_, _, _) = self.scr.po_fetch();
        let target = self.input_target.take();
        self.input = None;
        match (target, value) {
            (Some(Target::Num(slot)), Val::N(v)) => {
                unsafe { *vars.add(slot) = v };
                self.input_value = v;
            }
            (Some(Target::Arr(a, idx)), Val::N(v)) => {
                self.num_set(a, idx, v);
                self.input_value = v;
            }
            (Some(Target::Str(v, groups)), Val::S(s)) => {
                self.str_assign(v, &groups, s)?;
            }
            _ => return Err(E_NONSENSE),
        }
        Ok(0)
    }

    /// The end of the INPUT statement (INPUT-1's tail).
    pub fn input_end(&mut self) {
        let s = &mut self.scr;
        let bc = s.mem.r16(S_POSN);
        let (mut b, mut c) = ((bc >> 8) as u8, bc as u8);
        let df = s.mem.r(DF_SZ);
        if df >= b {
            c = 0x21;
            b = df;
        }
        s.mem.w16(S_POSN, (b as u16) << 8 | c as u16);
        s.mem.w(SCR_CT, 0x19u8.wrapping_sub(b));
        s.mem.set_bit(TV_FLAG, 0, false);
        let _ = s.cl_set(b, c);
        s.cls_lower();
        self.input = None;
    }

    fn key_click(&mut self) {
        let pip = self.m().r(PIP) as f64;
        self.machine().beep(0.0006 + pip * 0.0001, 24.0);
    }

    fn rasp(&mut self) {
        let r = self.m().r(RASP) as f64;
        self.machine().beep(r / 400.0, -30.0);
    }
}

/// OUT-FLASH: print a character with FLASH 1, OVER 0, INVERSE 0.
fn out_flash(s: &mut Screen, ch: u8) {
    let at = s.mem.r(ATTR_T);
    let mt = s.mem.r(MASK_T);
    let pf = s.mem.r(P_FLAG);
    s.mem.w(ATTR_T, at | 0x80);
    s.mem.w(MASK_T, mt & 0x7F);
    s.mem.w(P_FLAG, 0);
    let _ = s.out(ch);
    s.mem.w(P_FLAG, pf);
    s.mem.w(ATTR_T, at);
    s.mem.w(MASK_T, mt);
}
