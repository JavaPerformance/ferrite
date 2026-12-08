//! A minimal 48K Spectrum around the workspace's Z80 core, for running the
//! real ROMs against the peripherals: no contention, no picture (the screen
//! is read back from memory), keyboard typed through the matrix.

#![allow(dead_code)]

use zx_peripherals::{Interface1, LightGun, ZxPrinter};

pub const FRAME_T: u64 = 69_888;

pub fn rom48() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../roms/48.rom")).expect("roms/48.rom")
}

/// The Interface 1 ROM, from $IF1_ROM or /root/thingy/third_party/if1/ (it
/// is copyrighted and never part of the repository).
pub fn rom_if1() -> Option<Vec<u8>> {
    let path = std::env::var("IF1_ROM").unwrap_or_else(|_| "/root/thingy/third_party/if1/if1-2.rom".into());
    match std::fs::read(&path) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("no Interface 1 ROM at {path} ({e}); set IF1_ROM");
            None
        }
    }
}

/// (t, port, value, wait, write).
pub type IoEvent = (u64, u16, u8, u32, bool);

pub struct Bus {
    pub mem: Vec<u8>,
    /// T-states since power-on.
    pub t: u64,
    pub frame_start: u64,
    /// Pressed keys per half-row.
    pub keys: [u8; 8],
    pub if1: Option<Interface1>,
    pub printer: Option<ZxPrinter>,
    /// Opcode fetches at 0x15DE (the editor's wait-for-key loop) this frame.
    pub idle_hits: u32,
    /// Opcode fetches from the Interface 1 ROM.
    pub if1_fetches: u64,
    pub border: u8,
    /// Interface 1 port accesses, kept if Some.
    pub io_log: Option<Vec<IoEvent>>,
    pub gun: Option<LightGun>,
}

/// Standard palette (normal 0xD7, bright 0xFF).
const PALETTE: [u32; 16] = [
    0xFF00_0000,
    0xFF00_00D7,
    0xFFD7_0000,
    0xFFD7_00D7,
    0xFF00_D700,
    0xFF00_D7D7,
    0xFFD7_D700,
    0xFFD7_D7D7,
    0xFF00_0000,
    0xFF00_00FF,
    0xFFFF_0000,
    0xFFFF_00FF,
    0xFF00_FF00,
    0xFF00_FFFF,
    0xFFFF_FF00,
    0xFFFF_FFFF,
];

/// Framebuffer pixel (352x296, paper at 48,48) from screen memory: the
/// harness draws no picture, the screen is static for its tests.
pub fn pixel_at(mem: &[u8], border: u8, x: usize, y: usize) -> u32 {
    if !(48..304).contains(&x) || !(48..240).contains(&y) {
        return PALETTE[border as usize & 7];
    }
    let (px, py) = (x - 48, y - 48);
    let bitmap = mem[0x4000 + ((py & 0xC0) << 5) + ((py & 7) << 8) + ((py & 0x38) << 2) + px / 8];
    let attr = mem[0x5800 + (py / 8) * 32 + px / 8];
    let bright = (attr >> 3) & 8;
    let ink = bitmap & (0x80 >> (px & 7)) != 0;
    PALETTE[(if ink { attr & 7 } else { (attr >> 3) & 7 } | bright) as usize]
}

impl Bus {
    fn rom_paged(&self) -> bool {
        self.if1.as_ref().is_some_and(|i| i.paged())
    }
}

impl z80::Bus for Bus {
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        let from_if1 = match self.if1.as_mut() {
            Some(i) => i.m1(addr),
            None => false,
        };
        self.t += 4;
        if from_if1 && addr < 0x4000 {
            self.if1_fetches += 1;
            self.if1.as_ref().unwrap().rom_read(addr)
        } else {
            if addr == 0x15DE && !self.rom_paged() {
                self.idle_hits += 1;
            }
            self.mem[addr as usize]
        }
    }

    fn read(&mut self, addr: u16) -> u8 {
        self.t += 3;
        if addr < 0x4000 && self.rom_paged() {
            return self.if1.as_ref().unwrap().rom_read(addr);
        }
        self.mem[addr as usize]
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.t += 3;
        if addr >= 0x4000 {
            self.mem[addr as usize] = value;
        }
    }

    fn internal(&mut self, _addr: u16, n: u32) {
        self.t += n as u64;
    }

    fn input(&mut self, port: u16) -> u8 {
        self.t += 4;
        let now = self.t - 1;
        let mut v = 0xFF;
        if port & 1 == 0 {
            let mut keys = 0x1F;
            for row in 0..8 {
                if port & (0x100 << row) == 0 {
                    keys &= !self.keys[row];
                }
            }
            v &= 0xA0 | keys;
        }
        if let Some(i) = self.if1.as_mut()
            && Interface1::decodes(port)
        {
            let r = i.read(port, now);
            v &= r.value;
            self.t += r.wait as u64;
            if let Some(log) = self.io_log.as_mut() {
                log.push((now, port, r.value, r.wait, false));
            }
        }
        if let Some(p) = self.printer.as_mut()
            && p.decodes(port)
        {
            v &= p.read(now);
        }
        if let Some(g) = self.gun.as_ref() {
            // Video T-state of the frame (no turbo here).
            let ft = (now - self.frame_start) as u32;
            let (mem, border) = (&self.mem, self.border);
            if let Some(bits) = g.port_read(port, ft, &|x, y| pixel_at(mem, border, x, y)) {
                v = bits.apply(v);
            }
        }
        v
    }

    fn output(&mut self, port: u16, value: u8) {
        self.t += 4;
        let now = self.t - 1;
        if port & 1 == 0 {
            self.border = value & 7;
        }
        if let Some(i) = self.if1.as_mut()
            && Interface1::decodes(port)
        {
            let w = i.write(port, value, now);
            self.t += w as u64;
            if let Some(log) = self.io_log.as_mut() {
                log.push((now, port, value, w, true));
            }
        }
        if let Some(p) = self.printer.as_mut()
            && p.decodes(port)
        {
            p.write(value, now);
        }
    }

    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }

    fn int_line(&mut self) -> bool {
        self.t - self.frame_start < 32
    }
}

pub struct Spectrum {
    pub cpu: z80::Z80,
    pub bus: Bus,
    pub frames: u64,
}

/// A key on the matrix: (half-row, bit).
pub type Key = (usize, u8);

pub const CAPS: Key = (0, 0);
pub const SYM: Key = (7, 1);
pub const ENTER: Key = (6, 0);
pub const SPACE: Key = (7, 0);

/// The key for a letter, digit or space.
pub fn key(c: char) -> Key {
    let rows = ["\0zxcv", "asdfg", "qwert", "12345", "09876", "poiuy", "\nlkjh", " \0mnb"];
    let c = c.to_ascii_lowercase();
    for (r, keys) in rows.iter().enumerate() {
        if let Some(b) = keys.find(c) {
            return (r, b as u8);
        }
    }
    panic!("no key for {c:?}")
}

/// What to press for each step of typing.
#[derive(Clone, Debug)]
pub enum Press {
    /// One or more keys together.
    Keys(Vec<Key>),
}

/// Parse a little typing language: plain characters are keys (letters
/// lower case; upper case adds CAPS SHIFT), `"`, `;`, `*`, `#`, `$`, `,`,
/// `:`, `=`, `.` use SYMBOL SHIFT, `{E}` enters extended mode, `{S0}` is
/// SYMBOL SHIFT + 0, `{N}` is ENTER, `{K x}` presses key x alone (for a
/// K-mode keyword).
pub fn keys(text: &str) -> Vec<Press> {
    let sym = |k: char| Press::Keys(vec![SYM, key(k)]);
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let p = match c {
            '{' => {
                let mut tag = String::new();
                for d in chars.by_ref() {
                    if d == '}' {
                        break;
                    }
                    tag.push(d);
                }
                match tag.as_str() {
                    "E" => Press::Keys(vec![CAPS, SYM]),
                    "N" => Press::Keys(vec![ENTER]),
                    t if t.starts_with('S') => sym(t.chars().nth(1).unwrap()),
                    t => panic!("bad tag {t}"),
                }
            }
            '"' => sym('p'),
            ';' => sym('o'),
            '*' => sym('b'),
            '#' => sym('3'),
            '$' => sym('4'),
            ',' => sym('n'),
            ':' => sym('z'),
            '=' => sym('l'),
            '.' => sym('m'),
            c if c.is_ascii_uppercase() => Press::Keys(vec![CAPS, key(c)]),
            c => Press::Keys(vec![key(c)]),
        };
        out.push(p);
    }
    out
}

impl Spectrum {
    pub fn new(if1: Option<Interface1>, printer: Option<ZxPrinter>) -> Spectrum {
        let mut mem = vec![0u8; 0x10000];
        mem[..0x4000].copy_from_slice(&rom48());
        Spectrum {
            cpu: z80::Z80::new(),
            bus: Bus {
                mem,
                t: 0,
                frame_start: 0,
                keys: [0; 8],
                if1,
                printer,
                idle_hits: 0,
                if1_fetches: 0,
                border: 7,
                io_log: None,
                gun: None,
            },
            frames: 0,
        }
    }

    pub fn run_frame(&mut self) {
        let end = self.bus.frame_start + FRAME_T;
        self.bus.idle_hits = 0;
        while self.bus.t < end {
            self.cpu.step(&mut self.bus);
        }
        self.bus.frame_start = end;
        self.frames += 1;
    }

    pub fn run_frames(&mut self, n: u64) {
        for _ in 0..n {
            self.run_frame();
        }
    }

    /// Boot to the copyright message.
    pub fn boot(&mut self) {
        self.run_frames(150);
        assert!(self.idle(), "ROM did not reach the editor");
    }

    /// The editor is waiting for a key.
    pub fn idle(&self) -> bool {
        self.bus.idle_hits > 20
    }

    pub fn type_keys(&mut self, presses: &[Press]) {
        for p in presses {
            let Press::Keys(ks) = p;
            for &(r, b) in ks {
                self.bus.keys[r] |= 1 << b;
            }
            self.run_frames(4);
            self.bus.keys = [0; 8];
            self.run_frames(7);
        }
    }

    /// Type a command (ending in `{N}`) and run until the editor waits again
    /// (at most `max_frames`). Returns the frames it took.
    pub fn command(&mut self, text: &str, max_frames: u64) -> Option<u64> {
        self.type_keys(&keys(text));
        let start = self.frames;
        // The last key's release frames already ran; wait for the editor.
        for _ in 0..max_frames {
            self.run_frame();
            if self.idle() {
                return Some(self.frames - start);
            }
        }
        None
    }

    pub fn peek(&self, addr: u16) -> u8 {
        self.bus.mem[addr as usize]
    }

    pub fn peek16(&self, addr: u16) -> u16 {
        u16::from_le_bytes([self.peek(addr), self.peek(addr.wrapping_add(1))])
    }

    /// The 8 pixel rows of character cell (col, row) of the screen.
    pub fn cell(&self, col: usize, row: usize) -> [u8; 8] {
        std::array::from_fn(|k| {
            let addr = 0x4000 + ((row & 0x18) << 8) + ((row & 7) << 5) + col + (k << 8);
            self.bus.mem[addr]
        })
    }

    /// Pixel row `y` (0..192) of the screen bitmap, 32 bytes.
    pub fn screen_row(&self, y: usize) -> [u8; 32] {
        std::array::from_fn(|c| {
            let addr = 0x4000 + ((y & 0xC0) << 5) + ((y & 7) << 8) + ((y & 0x38) << 2) + c;
            self.bus.mem[addr]
        })
    }

    /// Screen line `row` as text, by matching cells against the ROM font
    /// (inverse cells too; unknown cells are '?').
    pub fn text_line(&self, row: usize) -> String {
        (0..32)
            .map(|col| {
                let cell = self.cell(col, row);
                for code in 0x20u8..0x80 {
                    let glyph = font_glyph(&self.bus.mem, code);
                    if cell == glyph || cell == glyph.map(|b| !b) {
                        return if code == 0x7F { '©' } else { code as char };
                    }
                }
                '?'
            })
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    pub fn screen_text(&self) -> Vec<String> {
        (0..24).map(|r| self.text_line(r)).collect()
    }
}

/// The ROM's 8x8 glyph for a character 0x20-0x7F.
pub fn font_glyph(rom: &[u8], code: u8) -> [u8; 8] {
    let base = 0x3D00 + (code as usize - 0x20) * 8;
    std::array::from_fn(|k| rom[base + k])
}
