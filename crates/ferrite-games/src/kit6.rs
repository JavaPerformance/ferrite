//! Kit 6 (games/kit scroll, stamp, camera, script) test support: a flat
//! program with Kit 3's files, maths and K6's modules, K6's blocks in the
//! free memory of Kit 3's test map; and the lean program the scroll
//! tests and the full-window test run on (core, util, frame, scroll).

use crate::kit2;

/// Kit 6's module files, in games/kit, in include order.
pub const KIT6_MODULES: [&str; 4] = ["scroll.asm", "stamp.asm", "camera.asm", "script.asm"];

/// Where Kit 6's blocks are in [`kit6_program`]: Kit 3's free test
/// memory ($AE00-$BBFF) and above $C000.
pub const SCL_TAB: u16 = 0xB000;
pub const SCL_VARS: u16 = 0xB100;
pub const CAM_VARS: u16 = 0xB120;
pub const SCR_VARS: u16 = 0xB140;
pub const SCR_TAB: u16 = 0xB180;
/// Test data: maps $B200-$BBFF, glyph planes $C800 (2 KB, page
/// aligned), rings $D000-$EFFF (maths' code is at $F000).
pub const MAPS: u16 = 0xB200;
pub const GLY: u16 = 0xC800;
pub const RING: u16 = 0xD000;
pub const RING_END: u16 = 0xF000;

/// A Kit 6 test program: [`kit2::kit3_program`] (Kit 1, frame, Kit 3
/// with Sprites 2) plus K6's modules, `code` (which defines `start`) at
/// $6800; maths (its code) at $F000.
pub fn kit6_program(defs: &str, code: &str) -> String {
    let defs = format!(
        "{}{defs}\nSCL_TAB equ ${SCL_TAB:04X}\nSCL_VARS equ ${SCL_VARS:04X}\nCAM_VARS equ ${CAM_VARS:04X}\n\
         SCR_VARS equ ${SCR_VARS:04X}\nSCR_TAB equ ${SCR_TAB:04X}\nMX_QSQ equ $C000\nMX_SIN equ $C400\n",
        defaults(defs)
    );
    let s = kit2::kit3_program(&defs, code);
    let tail = "code_end:\n";
    let at = s.rfind(tail).expect("kit3_program's end");
    let mut out = s[..at].to_string();
    for m in KIT6_MODULES {
        out += &format!(" include \"{m}\"\n");
    }
    out += &s[at..];
    out += &format!("\n org ${RING_END:04X}\n include \"maths.asm\"\nmaths_end:\n assert maths_end <= GLYPHS\n");
    out
}

/// K6's configuration (zxc's defaults); `defs` may set any first.
fn defaults(defs: &str) -> String {
    let all = [("SCL_MAX", "4"), ("SCL_T0", "400"), ("SCL_TURBO", "2400"), ("SCR_MAX", "8"), ("SCR_XO0", "0"), ("SCR_EV", "16"), ("MX_RECIP", "0")];
    let mut s = String::new();
    for (name, value) in all {
        if !defs.lines().any(|l| l.split_whitespace().next() == Some(name)) {
            s += &format!("{name} equ {value}\n");
        }
    }
    s
}

/// The flat Z80 on an assembled Kit 6 program.
pub fn cpu(defs: &str, code: &str) -> kit2::Cpu {
    kit2::Cpu::new(&kit2::assemble(&kit6_program(defs, code)))
}

/// The lean scroll program: core, util, frame and scroll only
/// ([`kit2::Map::Low`]: code $6000-$7AFF, stack below $7C00, the IM2
/// table $7C00), SCL_TAB $7E00, SCL_VARS $7E80, `code` first; $7F00-
/// $BFFF free for rings (the 128K's second screen pages in at $C000).
pub fn scroll_program(code: &str) -> String {
    let code = format!("{}SCL_TAB equ $7E00\nSCL_VARS equ $7E80\n{code}", defaults(code));
    kit2::program(kit2::Map::Low, &["util.asm", "frame.asm", "scroll.asm"], &code)
}

// ---------------------------------------------------------- the model

/// A scroll layer's definition (struct scl_def) and the picture it must
/// show: the Rust model tests/kit6.rs and tests/kit6_window.rs check
/// scroll.asm against.
#[derive(Clone, Copy, Debug)]
pub struct LayerDef {
    pub top: u8,
    pub lines: u8,
    pub col: u8,
    pub cols: u8,
    pub shift: u8,
    pub flags: u8,
    pub ring: u16,
    pub map: u16,
    pub width: u16,
    pub glyphs: u16,
    pub mask: u8,
}

pub const SCL_FINE: u8 = 1;
pub const SCL_WIDE: u8 = 2;
pub const SCL_MAP: u8 = 4;
pub const SCL_VERT: u8 = 8;
pub const SCL_CHASE: u8 = 16;

impl LayerDef {
    /// The definition at `at` (16 bytes).
    pub fn read(peek: &dyn Fn(u16) -> u8, at: u16) -> LayerDef {
        let w = |o: u16| peek(at + o) as u16 | (peek(at + o + 1) as u16) << 8;
        LayerDef {
            top: peek(at),
            lines: peek(at + 1),
            col: peek(at + 2),
            cols: peek(at + 3),
            shift: peek(at + 4),
            flags: peek(at + 5),
            ring: w(6),
            map: w(8),
            width: w(10),
            glyphs: w(12),
            mask: peek(at + 14),
        }
    }

    pub fn bytes(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0] = self.top;
        b[1] = self.lines;
        b[2] = self.col;
        b[3] = self.cols;
        b[4] = self.shift;
        b[5] = self.flags;
        b[6..8].copy_from_slice(&self.ring.to_le_bytes());
        b[8..10].copy_from_slice(&self.map.to_le_bytes());
        b[10..12].copy_from_slice(&self.width.to_le_bytes());
        b[12..14].copy_from_slice(&self.glyphs.to_le_bytes());
        b[14] = self.mask;
        b
    }

    /// The layer's position at camera `cam` (x, or y for a vertical one).
    pub fn position(&self, cam: u16) -> usize {
        if self.shift >= 16 { 0 } else { (cam >> self.shift) as usize }
    }

    /// The pixel the layer shows on its line k (screen line top + k),
    /// pixel px of its window, at camera `cam`.
    pub fn want(&self, peek: &dyn Fn(u16) -> u8, cam: u16, k: usize, px: usize) -> u8 {
        let glyph = |tile: u8, line: usize| peek(self.glyphs + (line * 256) as u16 + tile as u16);
        let pos = self.position(cam);
        let w = self.width as usize;
        if self.flags & SCL_VERT != 0 {
            let y = if self.flags & SCL_MAP != 0 { (pos % (w * 8) + k) % (w * 8) } else { (pos + k) & self.mask as usize };
            let tile = peek(self.map + ((y >> 3) * 32 + self.col as usize + (px >> 3)) as u16);
            (glyph(tile, y & 7) >> (7 - (px & 7))) & 1
        } else {
            let pos = if self.flags & SCL_MAP != 0 { pos % (w * 8) } else { pos };
            let step = if self.flags & SCL_FINE != 0 { pos & !1 } else { pos & !7 };
            let x = step + px;
            let col = if self.flags & SCL_MAP != 0 { (x >> 3) % w } else { (x >> 3) & 31 };
            let tile = peek(self.map + ((k >> 3) * w + col) as u16);
            (glyph(tile, k & 7) >> (7 - (x & 7))) & 1
        }
    }

    /// Line k's bytes as the model has them at camera `cam`.
    pub fn line(&self, peek: &dyn Fn(u16) -> u8, cam: u16, k: usize) -> Vec<u8> {
        (0..self.cols as usize).map(|j| (0..8).fold(0u8, |a, b| a << 1 | self.want(peek, cam, k, j * 8 + b))).collect()
    }
}

/// The screen address of line y (screen 0; | $8000 for screen 1 paged at
/// $C000).
pub fn line_addr(y: usize) -> u16 {
    (0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2)) as u16
}

/// The full-window test (games/scrolltest/window.asm) for a machine: the
/// 48K's layout puts the code at $8000 (uncontended; the copy must keep
/// ahead of the next frame's beam), the rings at $9000-$CFFF, glyphs
/// $E000, the map $E800, SCL_TAB $F000, the IM2 table $FD00; the 128K's
/// is [`scroll_program`]'s, code at $6000, glyphs $7000, the map
/// $7800, the rings $8000-$BFFF (below the second screen).
pub fn window_program(model: zx::Model) -> String {
    let src = std::fs::read_to_string(crate::games_dir().join("scrolltest/window.asm")).expect("window.asm");
    if model == zx::Model::Spectrum48k {
        let mut s = format!(
            "{}SCL_TAB equ $F000\nSCL_VARS equ $F100\nGLY equ $E000\nMAP equ $E800\nRING equ $9000\n\
             KIT_VARS equ $5B00\nMIRROR_BUF equ $5E00\nMIRROR_START equ $DB00\nFR_VARS equ $F200\nFR_TASK_TAB equ $F210\n\
             IM2_PAGE equ $FD\nSTACK_TOP equ $FD00\n org $8000\n{src}\n include \"core.asm\"\n",
            defaults("")
        );
        for m in ["util.asm", "frame.asm", "scroll.asm"] {
            s += &format!(" include \"{m}\"\n");
        }
        s += "code_end:\n assert code_end <= RING\n";
        s
    } else {
        scroll_program(&format!("GLY equ $7000\nMAP equ $7800\nRING equ $8000\n{src}\n assert code_end <= GLY\n"))
    }
}
