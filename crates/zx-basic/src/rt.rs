//! The runtime: BASIC's variables (strings and arrays; numeric scalars
//! live in the compiled program's variable block), the screen, keyboard,
//! sound, DATA, GO SUB, and the error reports - all following the ROM.

use std::time::Instant;

use crate::parse::{DataItem, DefFn, Symbols};
use crate::romfp;
pub use crate::screen::*;

pub const FRAMES: u16 = 0x5C78;
pub const SEED: u16 = 0x5C76;
pub const PPC: u16 = 0x5C45;
pub const SUBPPC: u16 = 0x5C47;
pub const NSPPC: u16 = 0x5C44;
pub const OLDPPC: u16 = 0x5C6E;
pub const OSPCC: u16 = 0x5C70;
pub const RAMTOP: u16 = 0x5CB2;
pub const E_LINE: u16 = 0x5C59;
pub const WORKSP: u16 = 0x5C61;
pub const STKEND: u16 = 0x5C65;
pub const LAST_K: u16 = 0x5C08;
pub const KSTATE: u16 = 0x5C00;
pub const MODE: u16 = 0x5C41;
pub const PIP: u16 = 0x5C39;
pub const RASP: u16 = 0x5C38;

// Report codes (ERR_NR values).
pub const E_OK: u8 = 0xFF;
pub const E_NEXT_WITHOUT_FOR: u8 = 0x00;
pub const E_VAR_NOT_FOUND: u8 = 0x01;
pub const E_SUBSCRIPT: u8 = 0x02;
pub const E_OUT_OF_MEMORY: u8 = 0x03;
pub const E_NUMBER_TOO_BIG: u8 = 0x05;
pub const E_RETURN: u8 = 0x06;
pub const E_STOP: u8 = 0x08;
pub const E_INVALID_ARG: u8 = 0x09;
pub const E_NONSENSE: u8 = 0x0B;
pub const E_OUT_OF_DATA: u8 = 0x0D;
pub const E_STOP_IN_INPUT: u8 = 0x10;
pub const E_FOR_WITHOUT_NEXT: u8 = 0x11;
pub const E_BREAK: u8 = 0x14;
pub const E_RAMTOP: u8 = 0x15;
pub const E_FN_WITHOUT_DEF: u8 = 0x18;
pub const E_PARAM: u8 = 0x19;

/// The bit pattern of an unassigned numeric variable.
pub const UNDEF_BITS: u64 = 0x7FF4_DEAD_0000_0000;

/// A numeric array as the compiled code sees it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NumArrayDesc {
    pub data: *mut f64,
    pub dims: *const u32,
    pub ndims: u32,
    pub _pad: u32,
}

impl Default for NumArrayDesc {
    fn default() -> Self {
        NumArrayDesc { data: std::ptr::null_mut(), dims: std::ptr::null(), ndims: 0, _pad: 0 }
    }
}

#[derive(Clone, Debug, Default)]
pub enum StrVar {
    #[default]
    Undef,
    Simple(Vec<u8>),
    Array { dims: Vec<u32>, data: Vec<u8> },
}

#[derive(Clone, Debug, Default)]
struct NumArray {
    dims: Vec<u32>,
    data: Vec<f64>,
}

/// What the program is waiting for.
#[derive(Clone, Debug, PartialEq)]
pub enum Wait {
    None,
    /// PAUSE: frames left (u32::MAX: PAUSE 0, until a key).
    Pause(u32),
}

/// Where a report happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportPos {
    pub code: u8,
    pub line: u16,
    pub stmt: u8,
}

/// Header shared with the compiled code (repr(C), fixed offsets).
#[repr(C)]
pub struct RtHeader {
    /// Non-zero: an error report is pending (ERR_NR + 1, so OK = 0x100).
    pub err: u32,
    /// Resume label for the next entry.
    pub resume: u32,
    /// Work units left before the generated code calls `rt_check`.
    pub budget: i32,
    pub _pad: u32,
    pub arrays: [NumArrayDesc; 26],
}

/// Work units between time checks.
pub const BUDGET: i32 = 2048;

#[repr(C)]
pub struct Rt {
    pub h: RtHeader,
    pub scr: Screen,
    pub machine: *mut zx::Machine,
    pub syms: Symbols,
    pub defs: Vec<DefFn>,
    pub data: Vec<DataItem>,
    pub data_from_line: Vec<usize>,
    pub line_numbers: Vec<u16>,
    pub lits: Vec<Vec<u8>>,
    pub strs: [StrVar; 26],
    arrays: [NumArray; 26],
    pub sstack: Vec<Vec<u8>>,
    /// DEF FN string parameter frames.
    pub fn_sparams: Vec<Vec<u8>>,
    pub fn_depth: u32,
    pub gosub: Vec<u32>,
    pub data_ptr: usize,
    pub wait: Wait,
    pub report: Option<ReportPos>,
    pub deadline: Instant,
    /// Input polls (INKEY$, IN, keyboard PEEKs) in the current frame.
    pub polls: u32,
    /// Ask the program to return at the next check (waiting for input).
    pub yield_wait: bool,
    pub frames_run: u64,
    /// Bytes the ROM would use for the variables, and what is available.
    pub mem_used: u32,
    pub mem_avail: u32,
    pub exact: bool,
    pub input: Option<crate::input::InputState>,
    /// Number of numeric variable slots (for VAL/INPUT evaluation).
    pub n_num: usize,
    pub started: bool,
    /// (line, statement) of each statement index of the compiled code.
    pub positions: Vec<(u16, u8)>,
    /// Resume id of the first statement of each line.
    pub line_first_id: Vec<u32>,
    /// f64 slots holding numeric values (cleared by CLEAR).
    pub vars_len: usize,
    /// FOR label slots (f64 index, letter) cleared by CLEAR.
    pub label_slots: Vec<(usize, u8)>,
    pub fn_frames: Vec<usize>,
    /// This entry follows an interrupt.
    pub new_frame: bool,
    pub input_value: f64,
    pub input_target: Option<crate::input::Target>,
    /// Work units per frame when throttled (see `Program::set_throttle`).
    pub throttle: Option<i32>,
}

pub type R<T> = Result<T, u8>;

fn report_char(code: u8) -> char {
    let n = code.wrapping_add(1);
    if n < 10 { (b'0' + n) as char } else { (b'A' + n - 10) as char }
}

impl Rt {
    pub fn new(
        syms: Symbols,
        defs: Vec<DefFn>,
        data: Vec<DataItem>,
        data_from_line: Vec<usize>,
        line_numbers: Vec<u16>,
        lits: Vec<Vec<u8>>,
        exact: bool,
    ) -> Box<Rt> {
        let n_num = syms.num_names.len();
        Box::new(Rt {
            h: RtHeader { err: 0, resume: 0, budget: BUDGET, _pad: 0, arrays: [NumArrayDesc::default(); 26] },
            scr: Screen::new(Mem::new()),
            machine: std::ptr::null_mut(),
            syms,
            defs,
            data,
            data_from_line,
            line_numbers,
            lits,
            strs: Default::default(),
            arrays: Default::default(),
            sstack: Vec::with_capacity(16),
            fn_sparams: Vec::new(),
            fn_depth: 0,
            gosub: Vec::new(),
            data_ptr: 0,
            wait: Wait::None,
            report: None,
            deadline: Instant::now(),
            polls: 0,
            yield_wait: false,
            frames_run: 0,
            mem_used: 0,
            mem_avail: 40000,
            exact,
            input: None,
            n_num,
            started: false,
            positions: Vec::new(),
            line_first_id: Vec::new(),
            vars_len: 0,
            label_slots: Vec::new(),
            fn_frames: Vec::new(),
            new_frame: false,
            input_value: 0.0,
            input_target: None,
            throttle: None,
        })
    }

    /// Charge expensive work against the time-check budget.
    #[inline]
    pub fn spend(&mut self, units: i32) {
        self.h.budget -= units;
    }

    #[inline]
    pub fn mem(&mut self) -> &mut Mem {
        &mut self.scr.mem
    }

    #[inline]
    pub fn m(&self) -> &Mem {
        &self.scr.mem
    }

    pub fn machine(&mut self) -> &mut zx::Machine {
        // SAFETY: set by Program::run for the duration of the call.
        unsafe { &mut *self.machine }
    }

    pub fn machine_ref(&self) -> &zx::Machine {
        unsafe { &*self.machine }
    }

    // ------------------------------------------------ machine sync

    /// Copy the machine's RAM into the memory image.
    pub fn load_memory(&mut self) {
        let m = unsafe { &*self.machine };
        let mem = &mut self.scr.mem;
        for a in 0x4000u32..0x10000 {
            mem.m[a as usize] = m.peek(a as u16);
        }
        mem.dirty = [false; 256];
    }

    /// Write changed memory back to the machine.
    pub fn flush_memory(&mut self) {
        let m = unsafe { &mut *self.machine };
        let mem = &mut self.scr.mem;
        let screen_dirty = (0x40..0x5B).any(|p| mem.dirty[p]);
        if screen_dirty {
            let s = m.screen_mut();
            s.copy_from_slice(&mem.m[0x4000..0x4000 + 6912]);
            for p in 0x40..0x5B {
                mem.dirty[p] = false;
            }
        }
        for p in 0x5Busize..0x100 {
            if mem.dirty[p] {
                mem.dirty[p] = false;
                let base = p << 8;
                for a in base..base + 256 {
                    if m.peek(a as u16) != mem.m[a] {
                        m.poke(a as u16, mem.m[a]);
                    }
                }
            }
        }
    }

    // ------------------------------------------------ interrupt

    /// The 50 Hz interrupt the frontend's frame stands for: FRAMES and
    /// the ROM's KEYBOARD routine.
    pub fn interrupt(&mut self) {
        let mem = self.mem();
        let f = mem.r16(FRAMES).wrapping_add(1);
        mem.w16(FRAMES, f);
        if f == 0 {
            let h = mem.r(FRAMES + 2).wrapping_add(1);
            mem.w(FRAMES + 2, h);
        }
        self.keyboard();
        self.polls = 0;
    }

    /// KEY-SCAN on the current key matrix: (D, E) and validity (Z flag).
    pub fn key_scan(&self) -> (u8, u8, bool) {
        let km = self.machine_ref().key_matrix();
        let mut d: u8 = 0xFF;
        let mut e: u8 = 0xFF;
        let mut l: u8 = 0x2F;
        for row in 0..8 {
            let mut h = km[row] & 0x1F;
            if h != 0 {
                let mut a = l;
                loop {
                    d = d.wrapping_add(1);
                    if d != 0 {
                        return (d, e, false); // three keys
                    }
                    loop {
                        a = a.wrapping_sub(8);
                        let c = h & 1 != 0;
                        h >>= 1;
                        if c {
                            break;
                        }
                    }
                    d = e;
                    e = a;
                    if h == 0 {
                        break;
                    }
                }
            }
            l = l.wrapping_sub(1);
        }
        let a = d.wrapping_add(1);
        if a == 0 || d == 0x27 || d == 0x18 {
            return (d, e, true);
        }
        // the E key may be SYMBOL SHIFT
        let (nd, ne) = (e, d);
        (nd, ne, nd == 0x18)
    }

    /// K-TEST: main code, or None.
    fn k_test(d: u8, e: u8) -> Option<(u8, u8)> {
        let b = d;
        if e >= 0x27 {
            return None;
        }
        if e == 0x18 && b & 0x80 != 0 {
            return None;
        }
        Some((romfp::ROM[0x0205 + e as usize], b))
    }

    /// K-DECODE.
    fn k_decode(e: u8, b: u8, c: u8, d: u8, flags2: u8) -> u8 {
        let a = e;
        let rom = romfp::ROM;
        if a < 0x3A {
            // digits, space, enter, shifts
            if a < b'0' {
                return a;
            }
            let c1 = c.wrapping_sub(1);
            if c1 & 0x80 != 0 {
                // K, L, C modes
                if b == 0xFF {
                    return a;
                }
                if b & 0x20 != 0 {
                    return rom[0x0230 + a as usize];
                }
                let a = a - 0x10;
                if a == 0x22 {
                    return b'@';
                }
                if a == 0x20 {
                    return b'_';
                }
                return a;
            }
            if c1 != 0 {
                // G mode
                if a == b'9' || a == b'0' {
                    return rom[0x0230 + a as usize];
                }
                let a = (a & 7) + 0x80;
                if b == 0xFF {
                    return a;
                }
                return a ^ 0x0F;
            }
            // E mode
            if b & 0x20 == 0 {
                return rom[0x0254 + a as usize];
            }
            if a >= b'8' {
                let a = a - 0x36;
                if b == 0xFF {
                    return a;
                }
                return a.wrapping_add(0xFE);
            }
            let a = a - 0x20;
            if b == 0xFF {
                return a;
            }
            return a + 8;
        }
        let c1 = c.wrapping_sub(1);
        if c1 & 0x80 != 0 {
            // K, L, C letters
            if b & 1 == 0 {
                return rom[0x0229 + a as usize];
            }
            if d & 0x08 == 0 {
                return a + 0xA5; // K mode tokens
            }
            if flags2 & 0x08 != 0 {
                return a;
            }
            if b != 0xFF {
                return a;
            }
            return a + 0x20;
        }
        if c1 == 0 {
            // E mode letters
            if b == 0xFF {
                return rom[0x01EB + a as usize];
            }
            return rom[0x0205 + a as usize];
        }
        a.wrapping_add(0x4F)
    }

    /// The ROM's KEYBOARD routine (KSTATE, LAST-K, repeats, FLAGS bit 5).
    pub fn keyboard(&mut self) {
        let (d, e, ok) = self.key_scan();
        if !ok {
            return;
        }
        let mem = self.mem();
        for set in [KSTATE, KSTATE + 4] {
            if mem.r(set) & 0x80 == 0 {
                let c = mem.r(set + 1).wrapping_sub(1);
                mem.w(set + 1, c);
                if c == 0 {
                    mem.w(set, 0xFF);
                }
            }
        }
        let Some((a, b)) = Self::k_test(d, e) else { return };
        let mem = self.mem();
        let mut hl = KSTATE;
        let mut repeat = mem.r(hl) == a;
        if !repeat {
            hl = KSTATE + 4;
            repeat = mem.r(hl) == a;
        }
        if repeat {
            mem.w(hl + 1, 5);
            let c = mem.r(hl + 2).wrapping_sub(1);
            mem.w(hl + 2, c);
            if c != 0 {
                return;
            }
            let rp = mem.r(0x5C0A);
            mem.w(hl + 2, rp);
            let code = mem.r(hl + 3);
            mem.w(LAST_K, code);
            mem.set_bit(FLAGS, 5, true);
            return;
        }
        // a new key needs a free set
        let set = if mem.r(KSTATE + 4) & 0x80 != 0 {
            KSTATE + 4
        } else if mem.r(KSTATE) & 0x80 != 0 {
            KSTATE
        } else {
            return;
        };
        mem.w(set, a);
        mem.w(set + 1, 5);
        let rd = mem.r(0x5C09);
        mem.w(set + 2, rd);
        let c = mem.r(MODE);
        let flags = mem.r(FLAGS);
        let flags2 = mem.r(FLAGS2);
        let code = Self::k_decode(a, b, c, flags, flags2);
        let mem = self.mem();
        mem.w(set + 3, code);
        mem.w(LAST_K, code);
        mem.set_bit(FLAGS, 5, true);
    }

    /// INKEY$: the key being pressed now, decoded in 'L' mode.
    pub fn inkey(&mut self) -> Vec<u8> {
        self.polls += 1;
        let (d, e, ok) = self.key_scan();
        if !ok {
            return Vec::new();
        }
        let Some((a, b)) = Self::k_test(d, e) else { return Vec::new() };
        let flags2 = self.m().r(FLAGS2);
        vec![Self::k_decode(a, b, 0, 0xFF, flags2)]
    }

    pub fn break_pressed(&self) -> bool {
        let km = self.machine_ref().key_matrix();
        // CAPS SHIFT (row 0 bit 0) and SPACE (row 7 bit 0)
        km[0] & 1 != 0 && km[7] & 1 != 0
    }

    // ------------------------------------------------ reports

    /// Line number for a statement position index.
    pub fn set_error(&mut self, code: u8) {
        if self.h.err == 0 {
            self.h.err = code as u32 + 1;
        }
    }

    /// MAIN-4: print the report in the lower screen and set the system
    /// variables as the ROM leaves them.
    pub fn print_report(&mut self, code: u8, line: u16, stmt: u8) {
        self.report = Some(ReportPos { code, line, stmt });
        let s = &mut self.scr;
        s.mem.w(ERR_NR, code);
        s.mem.w16(PPC, line);
        s.mem.w(SUBPPC, stmt);
        s.mem.set_bit(FLAGS, 5, false);
        s.mem.w(0x5C71, 0); // FLAGX
        s.mem.w(0x5C60, 0); // X_PTR hi
        s.mem.w16(0x5C0B, 0); // DEFADD
        s.mem.w16(0x5C16, 1); // stream 0 -> K
        s.cls_lower();
        s.mem.set_bit(TV_FLAG, 5, true);
        let n = code.wrapping_add(1);
        let c = report_char(code);
        let _ = s.out(c as u8);
        let _ = s.out(b' ');
        let _ = s.po_msg(0x1391, n);
        let _ = s.po_msg(0x1536, 0);
        out_num_1(s, line);
        let _ = s.out(b':');
        out_num_1(s, stmt as u16);
        let mut sub = stmt;
        if n != 0 && (n == 9 || n == 0x15) {
            sub = sub.wrapping_add(1);
            s.mem.w(SUBPPC, sub);
        }
        if n != 0 {
            s.mem.w16(OLDPPC, line);
            s.mem.w(OSPCC, sub);
        }
        s.mem.w(NSPPC, 0xFF);
        s.mem.set_bit(FLAGS, 3, false);
    }

    pub fn report_text(code: u8, line: u16, stmt: u8) -> String {
        format!("{} {}, {}:{}", report_char(code), report_message(code.wrapping_add(1)), line, stmt)
    }

    // ------------------------------------------------ RUN / CLEAR

    /// What typing RUN does before the first line: MAIN-3's CLS-LOWER and
    /// SCR-CT, then RUN = RESTORE 0 + CLEAR 0.
    pub fn run_start(&mut self) -> R<()> {
        let s = &mut self.scr;
        if s.mem.bit(FLAGS2, 0) {
            s.cl_all();
        }
        s.cls_lower();
        let sp = s.mem.r(S_POSN + 1);
        s.mem.w(SCR_CT, 0x19u8.wrapping_sub(sp));
        s.mem.set_bit(FLAGS, 7, true);
        s.mem.w(ERR_NR, 0xFF);
        self.restore(0);
        self.clear(0)
    }

    /// CLEAR n.
    pub fn clear(&mut self, n: u16) -> R<()> {
        self.strs = Default::default();
        for a in self.arrays.iter_mut() {
            *a = NumArray::default();
        }
        self.h.arrays = [NumArrayDesc::default(); 26];
        self.gosub.clear();
        self.mem_used = 0;
        self.scr.cls();
        let mem = self.mem();
        let ramtop = if n == 0 { mem.r16(RAMTOP) } else { n };
        let stkend = mem.r16(STKEND);
        if (stkend as u32 + 50) >= ramtop as u32 || ramtop > mem.r16(0x5CB4) {
            return Err(E_RAMTOP);
        }
        mem.w16(RAMTOP, ramtop);
        let free = ramtop as i64 - mem.r16(WORKSP) as i64 - 120;
        self.mem_avail = free.max(0) as u32;
        Ok(())
    }

    /// Account for `bytes` more variable space (report 4 when full).
    pub fn alloc(&mut self, bytes: u32) -> R<()> {
        let gos = self.gosub.len() as u32 * 3;
        if self.mem_used + bytes + gos > self.mem_avail {
            return Err(E_OUT_OF_MEMORY);
        }
        self.mem_used += bytes;
        Ok(())
    }

    pub fn free(&mut self, bytes: u32) {
        self.mem_used = self.mem_used.saturating_sub(bytes);
    }

    // ------------------------------------------------ DATA

    pub fn restore(&mut self, line: u16) {
        let i = self.line_numbers.partition_point(|&l| l < line);
        self.data_ptr = self.data_from_line[i.min(self.data_from_line.len() - 1)];
    }

    // ------------------------------------------------ memory and ports

    pub fn peek(&mut self, a: u16) -> u8 {
        // Reading the keyboard or the clock counts as polling for input.
        if (0x5C00..0x5C0B).contains(&a) || (0x5C78..0x5C7B).contains(&a) {
            self.polls += 1;
        }
        self.m().r(a)
    }

    pub fn poke(&mut self, a: u16, v: u8) {
        self.mem().w(a, v);
    }

    /// IN: the ULA port (keyboard half-rows, EAR low), 0xFF elsewhere.
    pub fn port_in(&mut self, p: u16) -> u8 {
        self.polls += 1;
        if p & 1 == 0 {
            let km = self.machine_ref().key_matrix();
            let mut keys = 0x1Fu8;
            for (row, &bits) in km.iter().enumerate() {
                if p & (0x100 << row) == 0 {
                    keys &= !bits;
                }
            }
            return 0xA0 | keys;
        }
        0xFF
    }

    /// OUT: the ULA port sets the border.
    pub fn port_out(&mut self, p: u16, v: u8) {
        if p & 1 == 0 {
            self.machine().set_border(v & 7);
        }
    }

    /// BEEP with the ROM's parameter checks.
    pub fn beep(&mut self, d: f64, p: f64) -> R<()> {
        let ip = p.floor();
        if !(-60.0..=69.0).contains(&ip) {
            return Err(E_INT_RANGE);
        }
        let t = find_int1(d)?;
        if t > 10 {
            return Err(E_INT_RANGE);
        }
        let f = 261.625_565_3 * 2f64.powf(p / 12.0);
        let cycles = (f * d + 0.5).floor();
        if !(0.0..=65535.0).contains(&cycles) {
            return Err(E_INT_RANGE);
        }
        let timing = (437_500.0 / f - 30.125 + 0.5).floor();
        if !(0.0..=65535.0).contains(&timing) {
            return Err(E_INT_RANGE);
        }
        if cycles >= 1.0 {
            self.machine().beep(d.max(0.0), p);
        }
        Ok(())
    }

    // ------------------------------------------------ RND

    pub fn rnd(&mut self) -> f64 {
        let seed = self.m().r16(SEED) as u32;
        let n = 75 * (seed + 1);
        let r = n % 65537;
        let s = r - 1;
        self.mem().w16(SEED, s as u16);
        s as f64 / 65536.0
    }

    pub fn randomize(&mut self, v: f64) -> R<()> {
        let n = find_int2(v)?;
        let n = if n == 0 { self.m().r16(FRAMES) } else { n };
        self.mem().w16(SEED, n);
        Ok(())
    }

    // ------------------------------------------------ strings

    pub fn spush(&mut self, s: Vec<u8>) {
        self.sstack.push(s);
    }

    pub fn spop(&mut self) -> Vec<u8> {
        self.sstack.pop().unwrap_or_default()
    }

    /// The value of a string variable with subscript groups (STK-VAR,
    /// SLICING).
    pub fn str_ref(&self, v: u8, groups: &[Vec<SubVal>]) -> R<Vec<u8>> {
        let (bytes, groups) = self.str_region(v, groups)?;
        let mut s = bytes.to_vec();
        for g in groups {
            s = slice(&s, &g)?;
        }
        Ok(s)
    }

    /// The string a variable refers to before slicing, plus the remaining
    /// slice groups.
    fn str_region<'a, 'g>(&'a self, v: u8, groups: &'g [Vec<SubVal>]) -> R<(&'a [u8], Vec<Vec<SubVal>>)> {
        match &self.strs[v as usize] {
            StrVar::Undef => Err(E_VAR_NOT_FOUND),
            StrVar::Simple(s) => Ok((s, groups.to_vec())),
            StrVar::Array { dims, data } => {
                if dims.len() == 1 {
                    return Ok((data, groups.to_vec()));
                }
                let (start, len, rest) = array_element(dims, groups)?;
                Ok((&data[start..start + len], rest))
            }
        }
    }

    /// LET a$(...) = s.
    pub fn str_assign(&mut self, v: u8, groups: &[Vec<SubVal>], new: Vec<u8>) -> R<()> {
        if groups.is_empty() {
            match &mut self.strs[v as usize] {
                StrVar::Array { dims, data } if dims.len() == 1 => {
                    procrustes(data, &new);
                    return Ok(());
                }
                StrVar::Array { .. } => return Err(E_SUBSCRIPT),
                StrVar::Simple(old) => {
                    let ol = old.len() as u32;
                    self.free(ol);
                    self.alloc(new.len() as u32)?;
                    self.strs[v as usize] = StrVar::Simple(new);
                    return Ok(());
                }
                StrVar::Undef => {
                    self.alloc(3 + new.len() as u32)?;
                    self.strs[v as usize] = StrVar::Simple(new);
                    return Ok(());
                }
            }
        }
        // A sliced or element destination: find the region, Procrustean.
        let (off, len) = self.dest_region(v, groups)?;
        let target: &mut [u8] = match &mut self.strs[v as usize] {
            StrVar::Simple(s) => &mut s[off..off + len],
            StrVar::Array { data, .. } => &mut data[off..off + len],
            StrVar::Undef => return Err(E_VAR_NOT_FOUND),
        };
        procrustes(target, &new);
        Ok(())
    }

    /// Offset and length of the destination of a sliced assignment.
    fn dest_region(&self, v: u8, groups: &[Vec<SubVal>]) -> R<(usize, usize)> {
        let (mut off, mut len, rest) = match &self.strs[v as usize] {
            StrVar::Undef => return Err(E_VAR_NOT_FOUND),
            StrVar::Simple(s) => (0usize, s.len(), groups.to_vec()),
            StrVar::Array { dims, data } => {
                if dims.len() == 1 {
                    (0, data.len(), groups.to_vec())
                } else {
                    array_element(dims, groups)?
                }
            }
        };
        for g in rest {
            let (a, l) = slice_range(len, &g)?;
            off += a;
            len = l;
        }
        Ok((off, len))
    }

    pub fn dim_str(&mut self, v: u8, dims: &[f64]) -> R<()> {
        let mut ds = Vec::with_capacity(dims.len());
        let mut total: u32 = 1;
        for &d in dims {
            let n = find_int2(d)?;
            if n == 0 {
                return Err(E_SUBSCRIPT);
            }
            ds.push(n as u32);
            total = total.checked_mul(n as u32).filter(|&t| t <= 0xFFFF).ok_or(E_OUT_OF_MEMORY)?;
        }
        self.free_str(v);
        self.alloc(4 + 2 * ds.len() as u32 + total)?;
        self.strs[v as usize] = StrVar::Array { dims: ds, data: vec![b' '; total as usize] };
        Ok(())
    }

    fn free_str(&mut self, v: u8) {
        let b = match &self.strs[v as usize] {
            StrVar::Undef => 0,
            StrVar::Simple(s) => 3 + s.len() as u32,
            StrVar::Array { dims, data } => 4 + 2 * dims.len() as u32 + data.len() as u32,
        };
        self.free(b);
        self.strs[v as usize] = StrVar::Undef;
    }

    pub fn dim_num(&mut self, v: u8, dims: &[f64]) -> R<()> {
        let mut ds = Vec::with_capacity(dims.len());
        let mut total: u32 = 5;
        for &d in dims {
            let n = find_int2(d)?;
            if n == 0 {
                return Err(E_SUBSCRIPT);
            }
            ds.push(n as u32);
            total = total.checked_mul(n as u32).filter(|&t| t <= 0xFFFF).ok_or(E_OUT_OF_MEMORY)?;
        }
        let old = &self.arrays[v as usize];
        let old_bytes = if old.dims.is_empty() { 0 } else { 4 + 2 * old.dims.len() as u32 + old.data.len() as u32 * 5 };
        self.free(old_bytes);
        self.arrays[v as usize] = NumArray::default();
        self.h.arrays[v as usize] = NumArrayDesc::default();
        self.alloc(4 + 2 * ds.len() as u32 + total)?;
        let a = &mut self.arrays[v as usize];
        a.data = vec![0.0; (total / 5) as usize];
        a.dims = ds;
        self.h.arrays[v as usize] = NumArrayDesc {
            data: a.data.as_mut_ptr(),
            dims: a.dims.as_ptr(),
            ndims: a.dims.len() as u32,
            _pad: 0,
        };
        Ok(())
    }

    /// Element index of a numeric array access (for the evaluator).
    pub fn num_index(&self, v: u8, subs: &[f64]) -> R<usize> {
        let a = &self.arrays[v as usize];
        if a.dims.is_empty() {
            return Err(E_VAR_NOT_FOUND);
        }
        if a.dims.len() != subs.len() {
            return Err(E_SUBSCRIPT);
        }
        let mut idx = 0usize;
        for (k, &s) in subs.iter().enumerate() {
            let n = find_int2(s)? as u32;
            if n == 0 || n > a.dims[k] {
                return Err(E_SUBSCRIPT);
            }
            idx = idx * a.dims[k] as usize + (n - 1) as usize;
        }
        Ok(idx)
    }

    pub fn num_get(&self, v: u8, idx: usize) -> f64 {
        self.arrays[v as usize].data[idx]
    }

    pub fn num_set(&mut self, v: u8, idx: usize, x: f64) {
        self.arrays[v as usize].data[idx] = x;
    }

}

/// An evaluated subscript item.
#[derive(Clone, Copy, Debug)]
pub enum SubVal {
    Num(f64),
    Range(Option<f64>, Option<f64>),
}

/// Element of a multi-dimensional string array: the first group holds
/// dims-1 subscripts and optionally a slice. Returns (start, len, rest).
fn array_element(dims: &[u32], groups: &[Vec<SubVal>]) -> R<(usize, usize, Vec<Vec<SubVal>>)> {
    let Some(first) = groups.first() else { return Err(E_SUBSCRIPT) };
    let n = dims.len() - 1;
    if first.len() < n {
        return Err(E_SUBSCRIPT);
    }
    let mut idx = 0usize;
    for k in 0..n {
        let SubVal::Num(s) = first[k] else { return Err(E_SUBSCRIPT) };
        let v = find_int2(s)? as u32;
        if v == 0 || v > dims[k] {
            return Err(E_SUBSCRIPT);
        }
        idx = idx * dims[k] as usize + (v - 1) as usize;
    }
    let elen = dims[n] as usize;
    let start = idx * elen;
    let mut rest = Vec::new();
    match first.len() - n {
        0 => {}
        1 => rest.push(vec![first[n]]),
        _ => return Err(E_NONSENSE),
    }
    rest.extend(groups[1..].iter().cloned());
    Ok((start, elen, rest))
}

/// SLICING: (start offset, length) of a slice of a string of length `len`.
pub fn slice_range(len: usize, g: &[SubVal]) -> R<(usize, usize)> {
    if g.is_empty() {
        return Ok((0, len));
    }
    if g.len() > 1 {
        return Err(E_NONSENSE);
    }
    let lim = len as u32;
    let mut bad = false;
    let check = |v: f64, bad: &mut bool| -> R<u32> {
        let n = find_int2(v)? as u32;
        if n == 0 || n > lim {
            *bad = true;
        }
        Ok(n)
    };
    let (a, b) = match g[0] {
        SubVal::Num(x) => {
            let a = check(x, &mut bad)?;
            (a, a)
        }
        SubVal::Range(f, t) => {
            let a = match f {
                Some(x) => check(x, &mut bad)?,
                None => 1,
            };
            let b = match t {
                Some(x) => check(x, &mut bad)?,
                None => lim,
            };
            (a, b)
        }
    };
    if b < a {
        return Ok((0, 0));
    }
    if bad {
        return Err(E_SUBSCRIPT);
    }
    Ok(((a - 1) as usize, (b - a + 1) as usize))
}

pub fn slice(s: &[u8], g: &[SubVal]) -> R<Vec<u8>> {
    let (a, l) = slice_range(s.len(), g)?;
    Ok(s[a..a + l].to_vec())
}

fn procrustes(target: &mut [u8], new: &[u8]) {
    for (i, t) in target.iter_mut().enumerate() {
        *t = *new.get(i).unwrap_or(&b' ');
    }
}

/// OUT-NUM-1: a line or statement number, no leading zeros.
pub fn out_num_1(s: &mut Screen, n: u16) {
    let mut v = n as u32;
    let mut leading = true;
    for div in [1000u32, 100, 10] {
        let d = v / div;
        v %= div;
        if d == 0 && leading {
            continue;
        }
        leading = false;
        let _ = s.out(b'0'.wrapping_add(d as u8));
    }
    let _ = s.out(b'0' + v as u8);
}

// ------------------------------------------------ number helpers

/// FP-TO-BC on an f64: rounded magnitude and sign (None: too big).
pub fn fp_to_bc(x: f64) -> R<(Option<u16>, bool)> {
    let f = romfp::from_f64(x).map_err(|_| E_INT_RANGE)?;
    romfp::fp_to_bc(f).map_err(|_| E_INT_RANGE)
}

/// FIND-INT2: 0..65535 or report B.
pub fn find_int2(x: f64) -> R<u16> {
    // fast path for exact small integers
    if x >= 0.0 && x <= 65535.0 && x.fract() == 0.0 {
        return Ok(x as u16);
    }
    match fp_to_bc(x)? {
        (Some(v), false) => Ok(v),
        _ => Err(E_INT_RANGE),
    }
}

/// FIND-INT1: 0..255 or report B.
pub fn find_int1(x: f64) -> R<u8> {
    let v = find_int2(x)?;
    if v > 255 { Err(E_INT_RANGE) } else { Ok(v as u8) }
}

/// STK-TO-A: rounded magnitude 0..255 and sign (1 or -1); report B.
pub fn stk_to_a(x: f64) -> R<(u8, bool)> {
    let f = romfp::from_f64(x).map_err(|_| E_INT_RANGE)?;
    match romfp::fp_to_a(f).map_err(|_| E_INT_RANGE)? {
        (Some(a), neg) => Ok((a, neg)),
        _ => Err(E_INT_RANGE),
    }
}

impl Rt {
    /// Store the variables in the ROM's VARS area (as the ROM would have
    /// them after running the program), moving the edit line and
    /// workspace pointers. Skipped if they do not fit.
    pub fn write_variables(&mut self, vars: &[f64], layout_n: usize, for_index: &[Option<usize>; 26]) {
        let mut out: Vec<u8> = Vec::new();
        let fp = |x: f64| romfp::from_f64(x).unwrap_or(romfp::ZERO);
        let undef = |x: f64| x.to_bits() == UNDEF_BITS;
        for (slot, name) in self.syms.num_names.iter().enumerate().take(layout_n) {
            let v = vars[slot];
            if undef(v) {
                continue;
            }
            let b = name.as_bytes();
            let l = (b[0] & 0x1F) as u8;
            if b.len() == 1 {
                let li = (b[0] - b'a') as usize;
                let label = for_index[li].map(|k| vars[layout_n + 3 * k + 2]).unwrap_or(0.0);
                if label != 0.0 {
                    let k = for_index[li].unwrap();
                    out.push(0xE0 | l);
                    out.extend_from_slice(&fp(v));
                    out.extend_from_slice(&fp(vars[layout_n + 3 * k]));
                    out.extend_from_slice(&fp(vars[layout_n + 3 * k + 1]));
                    let id = label as usize;
                    let (line, stmt) = self.positions.get(id.wrapping_sub(1)).copied().unwrap_or((0, 1));
                    out.extend_from_slice(&line.to_le_bytes());
                    out.push(stmt);
                } else {
                    out.push(0x60 | l);
                    out.extend_from_slice(&fp(v));
                }
            } else {
                out.push(0xA0 | l);
                for (i, &c) in b[1..].iter().enumerate() {
                    out.push(if i + 2 == b.len() { c | 0x80 } else { c });
                }
                out.extend_from_slice(&fp(v));
            }
        }
        for (i, a) in self.arrays.iter().enumerate() {
            if a.dims.is_empty() {
                continue;
            }
            let len = 1 + 2 * a.dims.len() + 5 * a.data.len();
            out.push(0x80 | (i as u8 + 1));
            out.extend_from_slice(&(len as u16).to_le_bytes());
            out.push(a.dims.len() as u8);
            for &d in &a.dims {
                out.extend_from_slice(&(d as u16).to_le_bytes());
            }
            for &x in &a.data {
                out.extend_from_slice(&fp(x));
            }
        }
        for (i, s) in self.strs.iter().enumerate() {
            let l = i as u8 + 1;
            match s {
                StrVar::Undef => {}
                StrVar::Simple(t) => {
                    out.push(0x40 | l);
                    out.extend_from_slice(&(t.len() as u16).to_le_bytes());
                    out.extend_from_slice(t);
                }
                StrVar::Array { dims, data } => {
                    let len = 1 + 2 * dims.len() + data.len();
                    out.push(0xC0 | l);
                    out.extend_from_slice(&(len as u16).to_le_bytes());
                    out.push(dims.len() as u8);
                    for &d in dims {
                        out.extend_from_slice(&(d as u16).to_le_bytes());
                    }
                    out.extend_from_slice(data);
                }
            }
        }
        let m = &mut self.scr.mem;
        let vars_at = m.r16(0x5C4B);
        let e_line = vars_at as u32 + out.len() as u32 + 1;
        let ramtop = m.r16(RAMTOP) as u32;
        if e_line + 2 + 0x50 + 0x100 >= ramtop {
            return;
        }
        for (i, &b) in out.iter().enumerate() {
            m.w(vars_at + i as u16, b);
        }
        let end = vars_at + out.len() as u16;
        m.w(end, 0x80);
        let e = end + 1;
        m.w(e, 0x0D);
        m.w(e + 1, 0x80);
        m.w16(E_LINE, e);
        m.w16(0x5C5B, e); // K_CUR
        m.w16(0x5C5D, e); // CH_ADD
        m.w16(0x5C5F, 0); // X_PTR
        m.w16(WORKSP, e + 2);
        m.w16(0x5C63, e + 2); // STKBOT
        m.w16(STKEND, e + 2);
    }
}
