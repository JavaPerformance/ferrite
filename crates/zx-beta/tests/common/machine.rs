//! A minimal 128K / Pentagon (or 48K) Spectrum around the workspace Z80 core
//! and the Beta 128: ROM/RAM paging through 7FFD, TR-DOS paging through
//! `Beta128::m1`, keyboard, 50 Hz interrupts, no contention (Pentagon).
#![allow(dead_code)]

use zx_beta::Beta128;

/// Pentagon frame: 320 lines of 224 T-states.
pub const FRAME: u32 = 71_680;

pub struct Machine {
    pub cpu: z80::Z80,
    pub bus: Bus,
}

pub struct Bus {
    pub roms: [Vec<u8>; 2],
    pub ram: Vec<Vec<u8>>,
    pub p7ffd: u8,
    /// 48K: no 7FFD, the 48 BASIC ROM (roms[1]) always selected.
    pub model48: bool,
    pub beta: Beta128,
    /// T-states into the current frame.
    pub t: u32,
    pub frame_base: u64,
    /// Keyboard half-rows, bit set = key pressed.
    pub keys: [u8; 8],
    /// Every port write the Beta accepted: (pc-less) port, value.
    pub beta_writes: Vec<(u16, u8)>,
    /// Number of M1 fetches made with TR-DOS paged in.
    pub dos_fetches: u64,
}

impl Machine {
    /// `rom0` the 128 editor ROM (unused on a 48K), `rom1` the 48 BASIC ROM.
    pub fn new(rom0: Vec<u8>, rom1: Vec<u8>, trdos: Vec<u8>, model48: bool) -> Machine {
        let bus = Bus {
            roms: [rom0, rom1],
            ram: vec![vec![0; 0x4000]; 8],
            p7ffd: if model48 { 0x30 } else { 0 },
            model48,
            beta: Beta128::new(trdos, 3_500_000),
            t: 0,
            frame_base: 0,
            keys: [0; 8],
            beta_writes: Vec::new(),
            dos_fetches: 0,
        };
        Machine {
            cpu: z80::Z80::new(),
            bus,
        }
    }

    pub fn run_frame(&mut self) {
        while self.bus.t < FRAME {
            self.cpu.step(&mut self.bus);
        }
        self.bus.t -= FRAME;
        self.bus.frame_base += FRAME as u64;
    }

    pub fn run_frames(&mut self, n: usize) {
        for _ in 0..n {
            self.run_frame();
        }
    }

    /// Run until PC reaches `pc` or `max_t` T-states have passed.
    pub fn run_until_pc(&mut self, pc: u16, max_t: u64) -> bool {
        let end = self.bus.now() + max_t;
        while self.bus.now() < end {
            if self.cpu.pc == pc {
                return true;
            }
            self.cpu.step(&mut self.bus);
            if self.bus.t >= FRAME {
                self.bus.t -= FRAME;
                self.bus.frame_base += FRAME as u64;
            }
        }
        false
    }

    /// Hold keys (`(row, bit)` pairs) for `frames` frames, then release
    /// them for `gap` frames.
    pub fn press(&mut self, keys: &[(usize, u8)], frames: usize, gap: usize) {
        for &(r, b) in keys {
            self.bus.keys[r] |= 1 << b;
        }
        self.run_frames(frames);
        self.bus.keys = [0; 8];
        self.run_frames(gap);
    }

    /// Type text: letters, digits, space, Enter ('\n'); one key at a time.
    pub fn type_text(&mut self, s: &str) {
        for ch in s.chars() {
            let k = key_for(ch).unwrap_or_else(|| panic!("no key for {ch:?}"));
            // The ROM only accepts the same key again after it has been
            // released for 5 interrupts.
            self.press(&[k], 3, 6);
        }
    }

    /// The screen as text, 24 lines of 32 characters, matching each 8x8
    /// cell against `font` (96 characters from 0x20; 768 bytes, the ROM font
    /// at 0x3D00). Unknown cells are `.`, blank cells spaces, inverse
    /// characters as their normal form.
    pub fn screen_text(&self, font: &[u8]) -> Vec<String> {
        let bank = if self.bus.p7ffd & 0x08 != 0 && !self.bus.model48 {
            7
        } else {
            5
        };
        let scr = &self.bus.ram[bank];
        (0..24)
            .map(|row| {
                (0..32)
                    .map(|col| {
                        let cell: Vec<u8> = (0..8)
                            .map(|l| scr[((row & 0x18) << 8) | (l << 8) | ((row & 7) << 5) | col])
                            .collect();
                        for (i, glyph) in font.chunks(8).enumerate() {
                            if glyph == &cell[..] || glyph.iter().zip(&cell).all(|(g, c)| *g == !*c)
                            {
                                return (0x20 + i as u8) as char;
                            }
                        }
                        '.'
                    })
                    .collect()
            })
            .collect()
    }
}

/// Keyboard position of a character: (half-row, bit).
pub fn key_for(ch: char) -> Option<(usize, u8)> {
    const ROWS: [&str; 8] = [
        "^zxcv", "asdfg", "qwert", "12345", "09876", "poiuy", "\nlkjh", " $mnb",
    ];
    let ch = ch.to_ascii_lowercase();
    for (r, keys) in ROWS.iter().enumerate() {
        if let Some(b) = keys.chars().position(|k| k == ch) {
            return Some((r, b as u8));
        }
    }
    None
}

pub const CAPS: (usize, u8) = (0, 0);
pub const SYMBOL: (usize, u8) = (7, 1);
pub const ENTER: (usize, u8) = (6, 0);

impl Bus {
    pub fn now(&self) -> u64 {
        self.frame_base + self.t as u64
    }

    fn basic_rom_selected(&self) -> bool {
        self.model48 || self.p7ffd & 0x10 != 0
    }

    #[inline]
    pub fn peek(&self, addr: u16) -> u8 {
        let a = addr as usize & 0x3FFF;
        match addr >> 14 {
            0 => {
                if self.beta.active() {
                    self.beta.rom()[a]
                } else {
                    self.roms[self.basic_rom_selected() as usize][a]
                }
            }
            1 => self.ram[5][a],
            2 => self.ram[2][a],
            _ => self.ram[(self.p7ffd & 7) as usize][a],
        }
    }

    pub fn poke(&mut self, addr: u16, v: u8) {
        let a = addr as usize & 0x3FFF;
        match addr >> 14 {
            0 => {}
            1 => self.ram[5][a] = v,
            2 => self.ram[2][a] = v,
            _ => self.ram[(self.p7ffd & 7) as usize][a] = v,
        }
    }
}

impl z80::Bus for Bus {
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        // The Beta sees M1 before the opcode is read: a fetch from 3Dxx
        // with the 48 ROM pages TR-DOS in for this very opcode.
        let basic = self.basic_rom_selected();
        if self.beta.m1(addr, basic) {
            self.dos_fetches += 1;
        }
        self.t += 4;
        self.peek(addr)
    }

    fn read(&mut self, addr: u16) -> u8 {
        self.t += 3;
        self.peek(addr)
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.t += 3;
        self.poke(addr, value);
    }

    fn internal(&mut self, _addr: u16, n: u32) {
        self.t += n;
    }

    fn input(&mut self, port: u16) -> u8 {
        self.t += 4;
        let now = self.now() - 1;
        if let Some(v) = self.beta.port_read(port, now) {
            return v;
        }
        if port & 1 == 0 {
            let mut v = 0xFF;
            for r in 0..8 {
                if port & (0x100 << r) == 0 {
                    v &= !self.keys[r];
                }
            }
            return v;
        }
        0xFF
    }

    fn output(&mut self, port: u16, value: u8) {
        self.t += 4;
        let now = self.now() - 1;
        if self.beta.port_write(port, value, now) {
            self.beta_writes.push((port, value));
            return;
        }
        if !self.model48 && port & 0x8002 == 0 && self.p7ffd & 0x20 == 0 {
            self.p7ffd = value;
        }
    }

    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }

    fn int_line(&mut self) -> bool {
        self.t < 32
    }
}
